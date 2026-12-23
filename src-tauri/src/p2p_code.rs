//! Ticket court d'un salon : dix caractères, par exemple `K7QX2-M9RTA`.
//!
//! Identifier l'hôte demande 32 octets, trop pour un ticket court. L'hôte publie donc une fiche
//! dans l'annuaire d'adresses d'Iroh, que l'app utilise déjà pour joindre un hôte, et le ticket
//! sert à la retrouver :
//! - la clé qui signe la fiche et le masque qui la rend illisible sont calculés depuis le ticket ;
//! - le ticket est lui-même l'empreinte de l'hôte et du salon. L'invité la recalcule : connaître
//!   le ticket ne suffit pas pour se faire passer pour l'hôte et récolter le mot de passe.
//!
//! Dix caractères ne font que 50 bits. Chaque calcul passe par Argon2id avec 64 Mio de mémoire
//! pour que les essayer tous reste hors de portée.

use std::fmt;
use std::time::Duration;

use anyhow::{Result, anyhow};
use argon2::{Algorithm, Argon2, Params, Version};
use iroh::address_lookup::{
    AddressLookup, EndpointData, PkarrPublisher, PkarrResolver, UserData,
};
use iroh::{Endpoint, EndpointId, SecretKey};
use iroh_gossip::{GossipReceiver, TopicId};
use futures_lite::StreamExt;
use url::Url;

use crate::p2p_sync::RoomTicket;

/// Annuaire public d'Iroh, celui du réglage `presets::N0`.
pub const DEFAULT_DIRECTORY: &str = iroh::address_lookup::N0_DNS_PKARR_RELAY_PROD;

/// Alphabet Crockford : ni I, ni L, ni O, ni U, pour éviter les confusions à la lecture.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_LEN: usize = 10;

// Changer ces valeurs rend illisibles les tickets déjà envoyés.
const CODE_SALT: &[u8] = b"your-music-sucks/room-code/1";
const RECORD_SALT: &[u8] = b"your-music-sucks/room-record/1";
const ARGON2_MEMORY_KIB: u32 = 64 * 1024;
const ARGON2_PASSES: u32 = 3;

/// Identité de l'hôte puis identifiant du salon.
const RECORD_LEN: usize = 64;
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(8);
/// Le salon vient peut-être d'ouvrir : sa fiche peut mettre un instant à apparaître.
const LOOKUP_ATTEMPTS: u32 = 3;
const LOOKUP_RETRY_DELAY: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomCode(String);

impl fmt::Display for RoomCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (start, end) = self.0.split_at(CODE_LEN / 2);
        write!(f, "{start}-{end}")
    }
}

impl RoomCode {
    /// Accepte minuscules, espaces et tirets, et corrige les confusions courantes (O/0, I/L/1).
    pub fn parse(raw: &str) -> Option<Self> {
        let mut code = String::with_capacity(CODE_LEN);
        for c in raw.chars().filter(|c| !c.is_whitespace() && *c != '-') {
            let c = match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            };
            if !c.is_ascii() || !ALPHABET.contains(&(c as u8)) {
                return None;
            }
            code.push(c);
        }
        (code.len() == CODE_LEN).then_some(Self(code))
    }

    /// Ticket d'un salon : toujours le même pour un même hôte et un même salon.
    pub async fn for_room(host_id: EndpointId, room_id: TopicId) -> Result<Self> {
        let [b0, b1, b2, b3, b4, b5, b6] =
            slow_hash(record_bytes(host_id, room_id).to_vec(), CODE_SALT).await?;
        let bits = u64::from_be_bytes([0, b0, b1, b2, b3, b4, b5, b6]);
        Ok(Self(
            (0..CODE_LEN)
                .map(|i| ALPHABET[(bits >> (5 * i)) as usize & 31] as char)
                .collect(),
        ))
    }

    /// Clé qui signe la fiche, et masque qui en cache le contenu à qui n'a pas le ticket.
    async fn record_keys(&self) -> Result<(SecretKey, [u8; RECORD_LEN])> {
        let keys: [u8; 32 + RECORD_LEN] =
            slow_hash(self.0.as_bytes().to_vec(), RECORD_SALT).await?;
        let mut seed = [0; 32];
        let mut mask = [0; RECORD_LEN];
        seed.copy_from_slice(&keys[..32]);
        mask.copy_from_slice(&keys[32..]);
        Ok((SecretKey::from_bytes(&seed), mask))
    }

    /// Publie la fiche du salon, et la renouvelle tant que la valeur retournée existe.
    pub async fn publish(
        &self,
        endpoint: &Endpoint,
        directory: &Url,
        room_id: TopicId,
    ) -> Result<PkarrPublisher> {
        let (key, mask) = self.record_keys().await?;
        let masked = xor(record_bytes(endpoint.id(), room_id), &mask);
        let mut data = EndpointData::default();
        data.set_user_data(Some(UserData::try_from(to_hex(&masked))?));
        let publisher = PkarrPublisher::builder(directory.clone())
            .dns_resolver(endpoint.dns_resolver()?.clone())
            .build(key, endpoint.tls_config().clone());
        publisher.update_endpoint_data(&data);
        Ok(publisher)
    }

    /// Retrouve l'hôte et le salon désignés par ce ticket.
    pub async fn resolve(
        &self,
        endpoint: &Endpoint,
        directory: &Url,
    ) -> Result<(EndpointId, TopicId)> {
        let (key, mask) = self.record_keys().await?;
        let resolver = PkarrResolver::builder(directory.clone())
            .dns_resolver(endpoint.dns_resolver()?.clone())
            .build(endpoint.tls_config().clone());

        for attempt in 1..=LOOKUP_ATTEMPTS {
            let found = tokio::time::timeout(LOOKUP_TIMEOUT, async {
                resolver.resolve(key.public())?.next().await
            })
            .await;
            match found {
                Ok(Some(Ok(item))) => {
                    let record = item.user_data().and_then(|data| from_hex(data.as_ref()));
                    return self.open_record(record, &mask).await;
                }
                Ok(Some(Err(err))) => tracing::info!("Fiche du salon introuvable : {err:#}"),
                Ok(None) => {}
                Err(_) => tracing::info!("L'annuaire des salons ne répond pas"),
            }
            if attempt < LOOKUP_ATTEMPTS {
                tokio::time::sleep(LOOKUP_RETRY_DELAY).await;
            }
        }
        Err(anyhow!(
            "Salon introuvable : vérifiez le ticket, votre connexion, et que le salon est ouvert."
        ))
    }

    /// Démasque la fiche et vérifie qu'elle vient bien de l'hôte désigné par le ticket.
    async fn open_record(
        &self,
        record: Option<[u8; RECORD_LEN]>,
        mask: &[u8; RECORD_LEN],
    ) -> Result<(EndpointId, TopicId)> {
        if let Some(record) = record.map(|masked| xor(masked, mask)) {
            let mut host = [0; 32];
            let mut room = [0; 32];
            host.copy_from_slice(&record[..32]);
            room.copy_from_slice(&record[32..]);
            let room_id = TopicId::from_bytes(room);
            if let Ok(host_id) = EndpointId::from_bytes(&host) {
                if Self::for_room(host_id, room_id).await? == *self {
                    return Ok((host_id, room_id));
                }
            }
        }
        tracing::warn!("Fiche de salon qui ne correspond pas au ticket : entrée refusée");
        Err(anyhow!("Ticket de salon invalide."))
    }
}

/// Ce que l'utilisateur colle pour rejoindre : ticket court, ou long ticket `vinyl1:` d'avant.
#[derive(Debug, Clone)]
pub enum RoomInvite {
    Code(RoomCode),
    Ticket(RoomTicket),
}

impl RoomInvite {
    pub fn parse(raw: &str) -> Result<Self> {
        match RoomCode::parse(raw) {
            Some(code) => Ok(Self::Code(code)),
            None => RoomTicket::decode(raw).map(Self::Ticket),
        }
    }
}

/// Salon ouvert par cet ordinateur.
pub struct HostedRoom {
    pub host_id: EndpointId,
    pub room_id: TopicId,
    /// Ticket court, à envoyer aux amis.
    pub code: RoomCode,
    /// Ticket complet `vinyl1:`, gardé dans le carnet et compris par la version 0.2.0.
    pub ticket: String,
    pub receiver: GossipReceiver,
}

/// Refus d'entrer comme invité dans un salon hébergé par cet ordinateur.
pub const OWN_ROOM_ERROR: &str = "Ce salon est le vôtre : relancez-le depuis « Mes Salons ».";

async fn slow_hash<const N: usize>(input: Vec<u8>, salt: &'static [u8]) -> Result<[u8; N]> {
    tokio::task::spawn_blocking(move || {
        let params = Params::new(ARGON2_MEMORY_KIB, ARGON2_PASSES, 1, Some(N))?;
        let mut out = [0; N];
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(&input, salt, &mut out)?;
        Ok::<_, argon2::Error>(out)
    })
    .await?
    .map_err(|e| {
        tracing::error!("Calcul du ticket échoué: {e}");
        anyhow!("Impossible de générer le ticket du salon.")
    })
}

fn record_bytes(host_id: EndpointId, room_id: TopicId) -> [u8; RECORD_LEN] {
    let mut record = [0; RECORD_LEN];
    record[..32].copy_from_slice(host_id.as_bytes());
    record[32..].copy_from_slice(room_id.as_bytes());
    record
}

fn xor(mut data: [u8; RECORD_LEN], mask: &[u8; RECORD_LEN]) -> [u8; RECORD_LEN] {
    for (byte, mask) in data.iter_mut().zip(mask) {
        *byte ^= mask;
    }
    data
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(raw: &str) -> Option<[u8; RECORD_LEN]> {
    if raw.len() != RECORD_LEN * 2 || !raw.is_ascii() {
        return None;
    }
    let mut out = [0; RECORD_LEN];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&raw[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_is_tolerant_but_rejects_anything_else() {
        let code = RoomCode::parse("K7QX2-M9RT0").expect("code");
        assert_eq!(code.to_string(), "K7QX2-M9RT0");
        assert_eq!(RoomCode::parse(" k7qx2 m9rto\n"), Some(code));
        assert_eq!(
            RoomCode::parse("ilo00-00000").map(|c| c.to_string()),
            Some("11000-00000".to_string())
        );
        for bad in ["", "K7QX2-M9RT", "K7QX2-M9RT00", "K7QX2-M9RTU", "é7QX2-M9RT0", "vinyl1:aa"] {
            assert_eq!(RoomCode::parse(bad), None, "{bad}");
        }
    }

    /// Valeur figée : si elle change, les tickets déjà envoyés ne fonctionnent plus.
    #[tokio::test]
    async fn code_is_stable_and_specific_to_the_host_and_room() {
        let host = SecretKey::from_bytes(&[7; 32]).public();
        let other = SecretKey::from_bytes(&[8; 32]).public();
        let room = TopicId::from_bytes([1; 32]);
        let code = RoomCode::for_room(host, room).await.expect("code");
        assert_eq!(code.to_string(), "2RSKH-7SY7X");
        assert_ne!(RoomCode::for_room(other, room).await.expect("code"), code);
        let other_room = TopicId::from_bytes([2; 32]);
        assert_ne!(RoomCode::for_room(host, other_room).await.expect("code"), code);
    }
}
