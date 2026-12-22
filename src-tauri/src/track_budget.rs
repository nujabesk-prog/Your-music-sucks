//! Limite de place occupée par la musique d'un salon, quelle que soit sa durée.
//!
//! Un morceau occupe jusqu'à deux fois sa taille : le fichier lu par le moteur audio, et la copie
//! du stockage de session qui sert à le partager.

use std::collections::HashSet;
use std::path::PathBuf;

use uuid::Uuid;

/// Place maximale occupée par la musique du salon : 2 Go.
pub const ROOM_TRACKS_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Morceau du salon présent sur le disque.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTrack {
    pub id: Uuid,
    pub size_bytes: u64,
    /// Copie gérée par l'application ; `None` pour un fichier personnel de l'utilisateur.
    pub app_copy: Option<PathBuf>,
    /// Copie du stockage de session.
    pub blob_hash: Option<String>,
}

impl StoredTrack {
    /// Vrai si effacer l'un priverait l'autre de son fichier.
    fn shares_files_with(&self, other: &Self) -> bool {
        (self.app_copy.is_some() && self.app_copy == other.app_copy)
            || (self.blob_hash.is_some() && self.blob_hash == other.blob_hash)
    }
}

/// Place occupée, en comptant une seule fois les fichiers communs à plusieurs morceaux.
fn used_bytes(tracks: &[StoredTrack]) -> u64 {
    let (mut files, mut blobs) = (HashSet::new(), HashSet::new());
    tracks
        .iter()
        .map(|t| {
            let file = t.app_copy.as_ref().is_some_and(|path| files.insert(path));
            let blob = t.blob_hash.as_ref().is_some_and(|hash| blobs.insert(hash));
            t.size_bytes * (u64::from(file) + u64::from(blob))
        })
        .sum()
}

/// Retire de `tracks` (du plus ancien au plus récent) les morceaux à effacer pour repasser sous
/// `max_bytes`, et les retourne. Le morceau en cours et la file (`needed`) ne sont jamais retirés.
pub fn take_tracks_over_budget(
    tracks: &mut Vec<StoredTrack>,
    needed: &HashSet<Uuid>,
    max_bytes: u64,
) -> Vec<StoredTrack> {
    let mut dropped = Vec::new();
    while used_bytes(tracks) > max_bytes {
        let oldest = tracks.iter().find(|t| {
            !tracks
                .iter()
                .any(|n| needed.contains(&n.id) && (n.id == t.id || n.shares_files_with(t)))
        });
        let Some(oldest) = oldest.cloned() else {
            break;
        };
        // Les morceaux qui partagent ses fichiers partent avec lui.
        let (gone, kept) = std::mem::take(tracks)
            .into_iter()
            .partition(|t| t.id == oldest.id || t.shares_files_with(&oldest));
        *tracks = kept;
        dropped.extend::<Vec<_>>(gone);
    }
    dropped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn received(name: &str, size_bytes: u64) -> StoredTrack {
        StoredTrack {
            id: Uuid::new_v4(),
            size_bytes,
            app_copy: Some(PathBuf::from(name)),
            blob_hash: Some(name.to_string()),
        }
    }

    #[test]
    fn oldest_played_tracks_go_first_and_needed_ones_stay() {
        let all = [received("a", 40), received("b", 40), received("c", 40), received("d", 40)];
        // 320 octets occupés : « a » est en cours, « d » est dans la file.
        let needed = HashSet::from([all[0].id, all[3].id]);

        let mut tracks = all.to_vec();
        assert!(take_tracks_over_budget(&mut tracks, &needed, 320).is_empty());
        assert_eq!(take_tracks_over_budget(&mut tracks, &needed, 250), [all[1].clone()]);
        assert_eq!(tracks, [all[0].clone(), all[2].clone(), all[3].clone()]);

        // Limite intenable : seuls les morceaux nécessaires restent.
        assert_eq!(take_tracks_over_budget(&mut tracks, &needed, 10), [all[2].clone()]);
        assert_eq!(tracks.len(), 2);
    }

    #[test]
    fn personal_files_count_once_and_shared_files_are_not_pulled_from_the_queue() {
        let mut personal = received("mien", 100);
        personal.app_copy = None;
        assert_eq!(used_bytes(&[personal.clone()]), 100);

        // Le même morceau, déjà joué puis remis dans la file.
        let played = received("a", 40);
        let queued = StoredTrack { id: Uuid::new_v4(), ..played.clone() };
        assert_eq!(used_bytes(&[played.clone(), queued.clone()]), 80);
        let mut tracks = vec![played, queued.clone(), personal.clone()];
        let needed = HashSet::from([queued.id]);
        assert_eq!(take_tracks_over_budget(&mut tracks, &needed, 90), [personal]);
        assert_eq!(tracks.len(), 2);
    }
}
