use anyhow::{Context, Result, anyhow};
use reqwest::{Method, Response, StatusCode, header::RETRY_AFTER};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const API_BASE: &str = "https://api.spotify.com/v1";

#[derive(Debug, Clone, Deserialize)]
pub struct SpotifyImage {
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UserProfile {
    pub id: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub product: Option<String>,
}

impl UserProfile {
    pub fn label(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Artist {
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Album {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub uri: Option<String>,
    pub name: String,
    #[serde(default)]
    pub images: Vec<SpotifyImage>,
    #[serde(default)]
    pub artists: Vec<Artist>,
    #[serde(default)]
    pub release_date: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Track {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub artists: Vec<Artist>,
    #[serde(default)]
    pub album: Option<Album>,
    #[serde(default)]
    pub is_local: bool,
}

impl Track {
    pub fn artists_line(&self) -> String {
        if self.artists.is_empty() {
            "Unknown Artist".to_string()
        } else {
            self.artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }
    }

    pub fn cover_url(&self) -> Option<&str> {
        self.album
            .as_ref()
            .and_then(|a| a.images.first())
            .map(|img| img.url.as_str())
    }

    pub fn album_name(&self) -> &str {
        self.album.as_ref().map(|a| a.name.as_str()).unwrap_or("")
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlaylistOwner {
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlaylistTracksRef {
    #[serde(default)]
    pub total: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub images: Option<Vec<SpotifyImage>>,
    #[serde(default)]
    pub owner: Option<PlaylistOwner>,
    #[serde(default, alias = "items")]
    pub tracks: Option<PlaylistTracksRef>,
}

impl Playlist {
    pub fn cover_url(&self) -> Option<&str> {
        self.images
            .as_ref()
            .and_then(|imgs| imgs.first())
            .map(|img| img.url.as_str())
    }

    pub fn track_count(&self) -> u32 {
        self.tracks.as_ref().map(|t| t.total).unwrap_or(0)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Device {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(rename = "type", default)]
    pub device_type: String,
    #[serde(default)]
    pub is_active: bool,
    #[serde(default)]
    pub volume_percent: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct PlaybackState {
    #[serde(default)]
    pub is_playing: bool,
    #[serde(default)]
    pub progress_ms: Option<u64>,
    #[serde(default)]
    pub shuffle_state: bool,
    #[serde(default)]
    pub repeat_state: String,
    #[serde(default)]
    pub device: Option<Device>,
    #[serde(default)]
    pub item: Option<Track>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
struct Paging<T> {
    #[serde(default = "Vec::new")]
    items: Vec<T>,
}

#[derive(Debug, Clone, Deserialize)]
struct PlaylistTrackItem {
    #[serde(default, alias = "item")]
    track: Option<Track>,
}

#[derive(Debug, Clone, Deserialize)]
struct SavedAlbumItem {
    album: Option<Album>,
}

#[derive(Debug, Clone, Deserialize)]
struct RecentTrackItem {
    track: Option<Track>,
}

#[derive(Debug, Clone, Deserialize)]
struct DevicesResponse {
    #[serde(default)]
    devices: Vec<Device>,
}

#[derive(Debug, Clone, Deserialize)]
struct SearchApiResponse {
    #[serde(default)]
    tracks: Option<Paging<Option<Track>>>,
    #[serde(default)]
    albums: Option<Paging<Option<Album>>>,
    #[serde(default)]
    playlists: Option<Paging<Option<Playlist>>>,
}

#[derive(Debug, Clone)]
pub struct SearchResults {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub playlists: Vec<Playlist>,
}

#[derive(Debug, Clone, Serialize)]
struct PlayRequest<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    context_uri: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    uris: Option<Vec<&'a str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    offset: Option<PlayOffset<'a>>,
}

#[derive(Debug, Clone, Serialize)]
struct PlayOffset<'a> {
    uri: &'a str,
}

pub struct SpotifyApi {
    http: reqwest::Client,
    base: String,
    retry_at: Mutex<Option<Instant>>,
}

impl SpotifyApi {
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            base: API_BASE.to_owned(),
            retry_at: Mutex::new(None),
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(base: String) -> Self {
        Self {
            base,
            ..Self::new(reqwest::Client::builder().no_proxy().build().unwrap())
        }
    }

    pub fn retry_at(&self) -> Option<Instant> {
        self.retry_at
            .lock()
            .unwrap()
            .filter(|at| *at > Instant::now())
    }

    fn record_rate_limit(&self, headers: &reqwest::header::HeaderMap) -> Instant {
        let delay = headers
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(30)
            .max(1);
        let until = Instant::now() + Duration::from_secs(delay.into());
        *self.retry_at.lock().unwrap() = Some(until);
        until
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<serde_json::Value>,
    ) -> Result<Response> {
        if let Some(until) = self.retry_at() {
            return Err(rate_limit_error(until));
        }
        let url = format!("{}{path}", self.base);
        let mut req = self.http.request(method, &url).bearer_auth(token);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req
            .send()
            .await
            .with_context(|| format!("Request failed: {path}"))?;
        let status = resp.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(rate_limit_error(self.record_rate_limit(resp.headers())));
        }
        if status == StatusCode::UNAUTHORIZED {
            return resp.error_for_status().map_err(Into::into);
        }
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Spotify API {path} returned {status}: {text}"));
        }
        Ok(resp)
    }

    async fn request_json<T: for<'de> Deserialize<'de>>(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<serde_json::Value>,
    ) -> Result<T> {
        self.request(method, path, token, body)
            .await?
            .json::<T>()
            .await
            .with_context(|| format!("Failed to decode JSON from {path}"))
    }

    async fn request_empty(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<serde_json::Value>,
    ) -> Result<()> {
        self.request(method, path, token, body).await?;
        Ok(())
    }

    pub async fn get_me(&self, token: &str) -> Result<UserProfile> {
        self.request_json(Method::GET, "/me", token, None).await
    }

    pub async fn get_playlists(&self, token: &str) -> Result<Vec<Playlist>> {
        let page: Paging<Option<Playlist>> = self
            .request_json(Method::GET, "/me/playlists?limit=50", token, None)
            .await?;
        Ok(page.items.into_iter().flatten().collect())
    }

    pub async fn get_playlist_tracks(&self, token: &str, playlist_id: &str) -> Result<Vec<Track>> {
        let path = format!("/playlists/{playlist_id}/items?limit=50");
        let page: Paging<PlaylistTrackItem> =
            self.request_json(Method::GET, &path, token, None).await?;
        Ok(page
            .items
            .into_iter()
            .filter_map(|i| i.track)
            .filter(|t| !t.uri.is_empty() && !t.is_local)
            .collect())
    }

    pub async fn get_liked_tracks(&self, token: &str) -> Result<Vec<Track>> {
        let page: Paging<PlaylistTrackItem> = self
            .request_json(Method::GET, "/me/tracks?limit=50", token, None)
            .await?;
        Ok(page
            .items
            .into_iter()
            .filter_map(|i| i.track)
            .filter(|t| !t.uri.is_empty() && !t.is_local)
            .collect())
    }

    pub async fn get_saved_albums(&self, token: &str) -> Result<Vec<Album>> {
        let page: Paging<SavedAlbumItem> = self
            .request_json(Method::GET, "/me/albums?limit=50", token, None)
            .await?;
        Ok(page.items.into_iter().filter_map(|i| i.album).collect())
    }

    pub async fn get_recently_played(&self, token: &str) -> Result<Vec<Track>> {
        let page: Paging<RecentTrackItem> = self
            .request_json(
                Method::GET,
                "/me/player/recently-played?limit=40",
                token,
                None,
            )
            .await?;
        Ok(page
            .items
            .into_iter()
            .filter_map(|i| i.track)
            .filter(|t| !t.uri.is_empty() && !t.is_local)
            .collect())
    }

    pub async fn get_album_tracks(&self, token: &str, album: &Album) -> Result<Vec<Track>> {
        let Some(album_id) = album.id.as_deref() else {
            return Ok(Vec::new());
        };
        let path = format!("/albums/{album_id}/tracks?limit=50");
        let page: Paging<Track> = self.request_json(Method::GET, &path, token, None).await?;
        Ok(page
            .items
            .into_iter()
            .map(|mut t| {
                if t.album.is_none() {
                    t.album = Some(album.clone());
                }
                t
            })
            .collect())
    }

    pub async fn search(&self, token: &str, query: &str) -> Result<SearchResults> {
        let encoded = url_encode(query);
        let path = format!("/search?q={encoded}&type=track,album,playlist&limit=10");
        let resp: SearchApiResponse = self.request_json(Method::GET, &path, token, None).await?;
        Ok(SearchResults {
            tracks: resp
                .tracks
                .map(|p| p.items)
                .unwrap_or_default()
                .into_iter()
                .flatten()
                .filter(|t| !t.uri.is_empty() && !t.is_local)
                .collect(),
            albums: resp
                .albums
                .map(|p| p.items.into_iter().flatten().collect())
                .unwrap_or_default(),
            playlists: resp
                .playlists
                .map(|p| p.items.into_iter().flatten().collect())
                .unwrap_or_default(),
        })
    }

    pub async fn get_playback_state(&self, token: &str) -> Result<Option<PlaybackState>> {
        let resp = self.request(Method::GET, "/me/player", token, None).await?;
        if resp.status() == StatusCode::NO_CONTENT {
            return Ok(None);
        }
        let state = resp
            .json::<PlaybackState>()
            .await
            .context("Invalid playback state JSON")?;
        Ok(Some(state))
    }

    pub async fn get_devices(&self, token: &str) -> Result<Vec<Device>> {
        let resp: DevicesResponse = self
            .request_json(Method::GET, "/me/player/devices", token, None)
            .await?;
        Ok(resp.devices)
    }

    pub async fn transfer_playback(&self, token: &str, device_id: &str, play: bool) -> Result<()> {
        self.request_empty(
            Method::PUT,
            "/me/player",
            token,
            Some(json!({
                "device_ids": [device_id],
                "play": play
            })),
        )
        .await
    }

    pub async fn play_context(
        &self,
        token: &str,
        device_id: Option<&str>,
        context_uri: Option<&str>,
        track_uris: Option<Vec<&str>>,
        offset_uri: Option<&str>,
    ) -> Result<()> {
        let path = match device_id {
            Some(id) => format!("/me/player/play?device_id={}", url_encode(id)),
            None => "/me/player/play".to_string(),
        };
        let payload = PlayRequest {
            context_uri,
            uris: track_uris,
            offset: offset_uri.map(|uri| PlayOffset { uri }),
        };
        let body = serde_json::to_value(payload)?;
        self.request_empty(Method::PUT, &path, token, Some(body))
            .await
    }

    pub async fn resume(&self, token: &str, device_id: Option<&str>) -> Result<()> {
        let path = match device_id {
            Some(id) => format!("/me/player/play?device_id={}", url_encode(id)),
            None => "/me/player/play".to_string(),
        };
        self.request_empty(Method::PUT, &path, token, None).await
    }

    pub async fn pause(&self, token: &str, device_id: Option<&str>) -> Result<()> {
        let path = match device_id {
            Some(id) => format!("/me/player/pause?device_id={}", url_encode(id)),
            None => "/me/player/pause".to_string(),
        };
        self.request_empty(Method::PUT, &path, token, None).await
    }

    pub async fn next_track(&self, token: &str, device_id: Option<&str>) -> Result<()> {
        let path = match device_id {
            Some(id) => format!("/me/player/next?device_id={}", url_encode(id)),
            None => "/me/player/next".to_string(),
        };
        self.request_empty(Method::POST, &path, token, None).await
    }

    pub async fn previous_track(&self, token: &str, device_id: Option<&str>) -> Result<()> {
        let path = match device_id {
            Some(id) => format!("/me/player/previous?device_id={}", url_encode(id)),
            None => "/me/player/previous".to_string(),
        };
        self.request_empty(Method::POST, &path, token, None).await
    }

    pub async fn seek(&self, token: &str, position_ms: u64, device_id: Option<&str>) -> Result<()> {
        let path = match device_id {
            Some(id) => format!(
                "/me/player/seek?position_ms={position_ms}&device_id={}",
                url_encode(id)
            ),
            None => format!("/me/player/seek?position_ms={position_ms}"),
        };
        self.request_empty(Method::PUT, &path, token, None).await
    }

    pub async fn set_volume(
        &self,
        token: &str,
        volume_percent: u8,
        device_id: Option<&str>,
    ) -> Result<()> {
        let vol = volume_percent.min(100);
        let path = match device_id {
            Some(id) => format!(
                "/me/player/volume?volume_percent={vol}&device_id={}",
                url_encode(id)
            ),
            None => format!("/me/player/volume?volume_percent={vol}"),
        };
        self.request_empty(Method::PUT, &path, token, None).await
    }

    pub async fn set_shuffle(
        &self,
        token: &str,
        state: bool,
        device_id: Option<&str>,
    ) -> Result<()> {
        let path = match device_id {
            Some(id) => format!(
                "/me/player/shuffle?state={state}&device_id={}",
                url_encode(id)
            ),
            None => format!("/me/player/shuffle?state={state}"),
        };
        self.request_empty(Method::PUT, &path, token, None).await
    }

    pub async fn set_repeat(
        &self,
        token: &str,
        state: &str,
        device_id: Option<&str>,
    ) -> Result<()> {
        let path = match device_id {
            Some(id) => format!(
                "/me/player/repeat?state={state}&device_id={}",
                url_encode(id)
            ),
            None => format!("/me/player/repeat?state={state}"),
        };
        self.request_empty(Method::PUT, &path, token, None).await
    }

    pub async fn check_saved_tracks(&self, token: &str, ids: &[String]) -> Result<Vec<bool>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let joined = ids.iter().take(50).cloned().collect::<Vec<_>>().join(",");
        let path = format!("/me/tracks/contains?ids={}", url_encode(&joined));
        self.request_json(Method::GET, &path, token, None).await
    }

    pub async fn save_track(&self, token: &str, track_id: &str) -> Result<()> {
        let path = format!("/me/tracks?ids={}", url_encode(track_id));
        self.request_empty(Method::PUT, &path, token, None).await
    }

    pub async fn remove_saved_track(&self, token: &str, track_id: &str) -> Result<()> {
        let path = format!("/me/tracks?ids={}", url_encode(track_id));
        self.request_empty(Method::DELETE, &path, token, None).await
    }
}

fn rate_limit_error(until: Instant) -> anyhow::Error {
    let seconds = until
        .saturating_duration_since(Instant::now())
        .as_secs_f64()
        .ceil();
    anyhow!("Spotify временно ограничил запросы. Повторите через {seconds} с.")
}

pub(crate) fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", byte)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_encode_handles_spaces_and_unicode() {
        assert_eq!(url_encode("daft punk"), "daft%20punk");
        assert_eq!(url_encode("a+b&c"), "a%2Bb%26c");
        assert_eq!(url_encode("кино"), "%D0%BA%D0%B8%D0%BD%D0%BE");
    }

    #[test]
    fn playlist_and_search_deserialization_handles_nulls() {
        let raw = r#"{
            "tracks": { "items": [{ "uri": "spotify:track:1", "name": "Song", "duration_ms": 180000, "artists": [{"name": "Artist"}], "album": null }] },
            "playlists": { "items": [null, { "id": "p1", "uri": "spotify:playlist:p1", "name": "Mix", "images": null, "tracks": {"total": 12} }] }
        }"#;
        let parsed: SearchApiResponse = serde_json::from_str(raw).unwrap();
        let tracks: Vec<_> = parsed.tracks.unwrap().items.into_iter().flatten().collect();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].artists_line(), "Artist");
        assert_eq!(tracks[0].album_name(), "");

        let playlists: Vec<Playlist> = parsed
            .playlists
            .unwrap()
            .items
            .into_iter()
            .flatten()
            .collect();
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0].track_count(), 12);
        assert!(playlists[0].cover_url().is_none());
    }

    #[test]
    fn playlist_reads_both_item_formats() {
        let page: Paging<PlaylistTrackItem> = serde_json::from_str(
            r#"{"items":[{"track":{"name":"A"}},{"item":{"name":"B"}},{"item":null}]}"#,
        )
        .unwrap();
        assert_eq!(
            page.items
                .into_iter()
                .filter_map(|row| row.track.map(|t| t.name))
                .collect::<Vec<_>>(),
            ["A", "B"]
        );
    }
}
