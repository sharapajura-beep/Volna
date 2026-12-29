//! Read metadata through the session already used by the built-in player.
use crate::spotify_api::{
    Album, Artist, Playlist, PlaylistTracksRef, SearchResults, SpotifyImage, Track,
};
use anyhow::{Result, ensure};
use librespot_core::{FileId, Session, SpotifyId};
use librespot_protocol::{
    extended_metadata::{BatchedEntityRequest, EntityRequest, ExtensionQuery},
    extension_kind::ExtensionKind,
    metadata,
    playlist4_external::SelectedListContent,
};
use protobuf::Message;
use std::collections::{HashMap, HashSet};

fn artists(items: &[metadata::Artist]) -> Vec<Artist> {
    items
        .iter()
        .map(|a| Artist {
            name: a.name().into(),
        })
        .collect()
}

fn parse_track(uri: &str, item: &metadata::Track) -> Option<Track> {
    let id = uri.strip_prefix("spotify:track:")?;
    if item.name().is_empty() {
        return None;
    }
    let album = item.album.as_ref().map(|a| {
        let id = SpotifyId::from_raw(a.gid())
            .and_then(|gid| gid.to_base62())
            .ok();
        let cover = a
            .cover_group
            .image
            .iter()
            .chain(&a.cover)
            .filter(|img| img.file_id().len() == 20)
            .min_by_key(|img| img.width().abs_diff(320));
        let images = cover
            .and_then(|image| FileId::from(image).to_base16().ok())
            .map(|file| SpotifyImage {
                url: format!("https://i.scdn.co/image/{file}"),
            })
            .into_iter()
            .collect();
        Album {
            uri: id.as_ref().map(|id| format!("spotify:album:{id}")),
            id,
            name: a.name().into(),
            images,
            artists: if a.artist.is_empty() {
                artists(&item.artist)
            } else {
                artists(&a.artist)
            },
            release_date: a
                .date
                .year
                .filter(|year| *year > 0)
                .map(|year| year.to_string()),
        }
    });
    Some(Track {
        id: Some(id.into()),
        uri: uri.into(),
        name: item.name().into(),
        duration_ms: item.duration().max(0) as u64,
        artists: artists(&item.artist),
        album,
        is_local: false,
    })
}

pub fn albums_from_tracks(tracks: &[Track]) -> Vec<Album> {
    let mut seen = HashSet::new();
    tracks
        .iter()
        .filter_map(|t| t.album.as_ref())
        .filter(|a| a.id.as_ref().is_some_and(|id| seen.insert(id)))
        .cloned()
        .collect()
}

pub async fn context_tracks(session: &Session, uri: &str) -> Result<Vec<Track>> {
    let sp = session.spclient();
    let context = sp.get_context(uri).await?;
    let uris: Vec<_> = context
        .pages
        .iter()
        .flat_map(|p| &p.tracks)
        .map(|track| track.uri())
        .filter(|uri| uri.starts_with("spotify:track:"))
        .collect();
    let mut tracks = Vec::new();
    for chunk in uris.chunks(40) {
        let request = BatchedEntityRequest {
            entity_request: chunk
                .iter()
                .map(|uri| EntityRequest {
                    entity_uri: uri.to_string(),
                    query: vec![ExtensionQuery {
                        extension_kind: ExtensionKind::TRACK_V4.into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let response = sp.get_extended_metadata(request).await?;
        // Spotify may reorder results or omit unavailable tracks.
        let mut found = HashMap::new();
        for entry in response
            .extended_metadata
            .into_iter()
            .flat_map(|r| r.extension_data)
        {
            if let Some(data) = entry.extension_data.as_ref()
                && let Ok(item) = metadata::Track::parse_from_bytes(&data.value)
                && let Some(track) = parse_track(&entry.entity_uri, &item)
            {
                found.insert(entry.entity_uri, track);
            }
        }
        tracks.extend(chunk.iter().filter_map(|uri| found.get(*uri).cloned()));
    }
    ensure!(
        uris.is_empty() || !tracks.is_empty(),
        "Spotify не вернул названия треков"
    );
    Ok(tracks)
}

pub async fn liked(session: &Session) -> Result<Vec<Track>> {
    context_tracks(
        session,
        &format!("spotify:user:{}:collection", session.username()),
    )
    .await
}

pub async fn search(session: &Session, query: &str) -> Result<SearchResults> {
    let encoded = crate::spotify_api::url_encode(query).replace("%20", "+");
    let tracks = context_tracks(session, &format!("spotify:search:{encoded}")).await?;
    Ok(SearchResults {
        albums: albums_from_tracks(&tracks),
        tracks,
        playlists: vec![],
    })
}

pub async fn playlists(session: &Session) -> Result<Vec<Playlist>> {
    let bytes = session.spclient().get_rootlist(0, Some(100)).await?;
    let root = SelectedListContent::parse_from_bytes(&bytes)?;
    Ok(root
        .contents
        .items
        .iter()
        .zip(&root.contents.meta_items)
        .filter_map(|(item, meta)| {
            let id = item.uri().strip_prefix("spotify:playlist:")?;
            let name = meta.attributes.name();
            if name.is_empty() {
                return None;
            }
            Some(Playlist {
                id: id.into(),
                uri: item.uri().into(),
                name: name.into(),
                description: None,
                owner: None,
                images: None,
                tracks: Some(PlaylistTracksRef {
                    total: meta.length().max(0) as u32,
                }),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn releases_are_unique_by_id_in_collection_order() {
        let tracks: Vec<Track> = serde_json::from_str(
            r#"[
            {"name":"1","album":{"id":"b","name":"Same"}},
            {"name":"2","album":{"id":"a","name":"Same"}},
            {"name":"3","album":{"id":"b","name":"Same"}},
            {"name":"4","album":null}]"#,
        )
        .unwrap();
        let albums = albums_from_tracks(&tracks);
        assert_eq!(
            albums
                .iter()
                .map(|a| a.id.as_deref().unwrap())
                .collect::<Vec<_>>(),
            ["b", "a"]
        );
    }
    #[test]
    fn parse_session_metadata_without_cover() {
        let item = metadata::Track {
            name: Some("Song".into()),
            duration: Some(150000),
            album: Some(metadata::Album {
                name: Some("Record".into()),
                gid: Some(vec![0; 16]),
                ..Default::default()
            })
            .into(),
            ..Default::default()
        };
        let track = parse_track("spotify:track:abc", &item).unwrap();
        assert_eq!(track.id.as_deref(), Some("abc"));
        assert_eq!(track.duration_ms, 150000);
        assert_eq!(track.album_name(), "Record");
        assert_eq!(track.cover_url(), None);
        assert!(parse_track("spotify:episode:abc", &item).is_none());
    }
}
