//! Maintain a spotify playlist with all rated songs, sorted by their rating

use std::time::Duration;

use anyhow::Context;
use dioxus::logger::tracing::warn;
use rspotify::clients::OAuthClient;
use rspotify_model::{FullPlaylist, PlayableId, SimplifiedPlaylist};

use crate::spotify::{
    USER_PLAYLISTS, analyze::TrackKey, caching::Cache, playback_options_server, playlist_tracks,
    playlist_tracks_server, ratings_server, spotify, user_playlists_server, user_server,
};

pub async fn handle_sorted_playlist() -> ! {
    loop {
        if let Err(e) = sorted_playlist("Sorted Rated Tracks", 0.).await {
            warn!("Failed to handle sorted playlist: {e:#}")
        }
        let cutoff = playback_options_server().await.value.rating_playlist_cutoff;
        if let Err(e) = sorted_playlist("Limited Sorted Rated Tracks", cutoff).await {
            warn!("Failed to handle limited sorted playlist: {e:#}")
        }

        tokio::time::sleep(Duration::from_mins(5)).await;
    }
}

async fn sorted_playlist(playlist_name: &str, cutoff: f32) -> anyhow::Result<()> {
    let spotify = spotify().await;
    let ratings = &ratings_server().await.value;

    let mut sorted = {
        let mut vec = ratings
            .tracks
            .iter()
            .map(|(_, (track, analyzation))| (track, analyzation.canonical_rating))
            .filter(|(_, rating)| *rating >= cutoff)
            .collect::<Vec<_>>();
        vec.sort_unstable_by_key(|(track, _)| TrackKey::from_track(track).to_string());
        vec.sort_by(|(_, a), (_, b)| b.total_cmp(a));
        vec.into_iter()
            .filter_map(|(track, _)| Some(PlayableId::Track(track.id.clone()?)))
    };

    let user_playlists = &user_playlists_server().await.value;
    let sorted_playlist_id = match user_playlists
        .iter()
        .find(|playlist| playlist.name == playlist_name)
    {
        Some(playlist) => playlist.id.clone(),
        None => {
            let playlist = spotify
                .user_playlist_create(
                    user_server().await.value.id.clone(),
                    playlist_name,
                    Some(false),
                    Some(false),
                    None,
                )
                .await
                .context("Creating playlist")?;

            let _ = USER_PLAYLISTS
                .update_cache(&(), |playlists| {
                    let mut playlists = playlists.cloned().unwrap_or_default();
                    playlists.push(SimplifiedPlaylist {
                        collaborative: playlist.collaborative,
                        external_urls: playlist.external_urls,
                        href: playlist.href,
                        id: playlist.id.clone(),
                        images: playlist.images,
                        name: playlist.name,
                        owner: playlist.owner,
                        public: playlist.public,
                        snapshot_id: playlist.snapshot_id,
                        tracks: Default::default(),
                        items: Default::default(),
                    });
                    Some(playlists)
                })
                .await;

            playlist.id
        }
    };

    // clear + add first items
    spotify
        .playlist_replace_items(
            sorted_playlist_id.clone(),
            sorted.by_ref().take(100).collect::<Vec<_>>(),
        )
        .await?;

    while let batch = sorted.by_ref().take(100).collect::<Vec<_>>()
        && !batch.is_empty()
    {
        spotify
            .playlist_add_items(sorted_playlist_id.clone(), batch, None)
            .await?;
    }

    Ok(())
}
