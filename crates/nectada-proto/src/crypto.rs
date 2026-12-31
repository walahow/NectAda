//! Protocol v2 cryptographic primitives:
//! - P-256 ECDH (`secp256r1`, uncompressed 65-byte SEC1 public points)
//! - PBKDF2-HMAC-SHA256 (100,000 iterations) for 6-digit Pairing PINs
//! - HKDF-SHA256 transcript-bound session key schedule
//! - Constant-time HMAC-SHA256 mutual proofs
//! - AES-256-GCM authenticated encryption for Control TCP and UDP/TCP Media packets
//! - 64-packet per-stream sliding anti-replay window for UDP media

use aes_gcm::aead::{Aead, AeadInPlace, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce, Tag};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use p256::ecdh::EphemeralSecret;
use p256::elliptic_curve::sec1::{FromEncodedPoint, ToEncodedPoint};
use p256::{EncodedPoint, PublicKey};
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use thiserror::Error;

use crate::{MediaHeader, StreamId, MEDIA_HEADER_LEN};

pub const GCM_TAG_LEN: usize = 16;
pub const NONCE_LEN: usize = 12;
pub const KEY_LEN: usize = 32;
pub const RANDOM_NONCE_LEN: usize = 16;
pub const P256_UNCOMPRESSED_PUB_LEN: usize = 65;
pub const PBKDF2_ITERATIONS: u32 = 100_000;

pub const DIR_CLIENT_TO_SERVER: u8 = 1;
pub const DIR_SERVER_TO_CLIENT: u8 = 2;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CryptoError {
    #[error("invalid public key encoding")]
    InvalidPublicKey,
    #[error("invalid base64 encoding")]
    InvalidBase64,
    #[error("invalid length: expected {expected}, got {actual}")]
    InvalidLength { expected: usize, actual: usize },
    #[error("authentication proof mismatch")]
    AuthFailed,
    #[error("AEAD encryption failed")]
    EncryptFailed,
    #[error("AEAD authentication/decryption failed")]
    DecryptFailed,
    #[error("replayed or stale media packet seq={0}")]
    ReplayDetected(u32),
    #[error("sequence counter exhausted; reconnect required")]
    SequenceExhausted,
    #[error("packet too short for authenticated media frame")]
    PacketTooShort,
}

/// Generate cryptographically secure random bytes.
pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    OsRng.fill_bytes(&mut buf);
    buf
}

/// Generate a random 16-byte hex ID (32 lowercase hex chars).
pub fn generate_hex_id() -> String {
    let bytes = random_bytes::<16>();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn b64_encode(bytes: &[u8]) -> String {
    B64.encode(bytes)
}

pub fn b64_decode(s: &str) -> Result<Vec<u8>, CryptoError> {
    B64.decode(s.trim()).map_err(|_| CryptoError::InvalidBase64)
}

pub fn b64_decode_fixed<const N: usize>(s: &str) -> Result<[u8; N], CryptoError> {
    let v = b64_decode(s)?;
    if v.len() != N {
        return Err(CryptoError::InvalidLength {
            expected: N,
            actual: v.len(),
        });
    }
    let mut out = [0u8; N];
    out.copy_from_slice(&v);
    Ok(out)
}

/// Ephemeral P-256 ECDH key pair.
pub struct EphemeralKeyPair {
    secret: EphemeralSecret,
    pub_uncompressed: [u8; P256_UNCOMPRESSED_PUB_LEN],
}

impl EphemeralKeyPair {
    pub fn generate() -> Self {
        let secret = EphemeralSecret::random(&mut OsRng);
        let public = PublicKey::from(&secret);
        let point = public.to_encoded_point(false);
        let mut pub_uncompressed = [0u8; P256_UNCOMPRESSED_PUB_LEN];
        pub_uncompressed.copy_from_slice(point.as_bytes());
        Self {
            secret,
            pub_uncompressed,
        }
    }

    pub fn public_bytes(&self) -> &[u8; P256_UNCOMPRESSED_PUB_LEN] {
        &self.pub_uncompressed
    }

    pub fn public_b64(&self) -> String {
        b64_encode(&self.pub_uncompressed)
    }

    /// Perform P-256 ECDH against a 65-byte uncompressed peer public key.
    pub fn diffie_hellman(self, peer_pub: &[u8]) -> Result<[u8; 32], CryptoError> {
        if peer_pub.len() != P256_UNCOMPRESSED_PUB_LEN || peer_pub[0] != 0x04 {
            return Err(CryptoError::InvalidPublicKey);
        }
        let point = EncodedPoint::from_bytes(peer_pub).map_err(|_| CryptoError::InvalidPublicKey)?;
        let peer_key_opt: Option<PublicKey> = PublicKey::from_encoded_point(&point).into();
        let peer_key = peer_key_opt.ok_or(CryptoError::InvalidPublicKey)?;
        let shared = self.secret.diffie_hellman(&peer_key);
        let mut out = [0u8; 32];
        out.copy_from_slice(&shared.raw_secret_bytes()[..]);
        Ok(out)
    }
}

/// Derive a 32-byte credential from a 6-digit pairing PIN using PBKDF2-HMAC-SHA256.
pub fn derive_pin_credential(
    pin: &str,
    device_id: &str,
    server_nonce: &[u8; RANDOM_NONCE_LEN],
) -> [u8; KEY_LEN] {
    let mut salt = Vec::with_capacity(15 + device_id.len() + RANDOM_NONCE_LEN);
    salt.extend_from_slice(b"nectada-v2-pin:");
    salt.extend_from_slice(device_id.as_bytes());
    salt.extend_from_slice(server_nonce);

    let mut out = [0u8; KEY_LEN];
    pbkdf2::pbkdf2_hmac::<Sha256>(pin.trim().as_bytes(), &salt, PBKDF2_ITERATIONS, &mut out);
    out
}

/// Compute SHA-256 handshake transcript hash binding identities, ephemeral keys, and nonces.
pub fn compute_transcript_hash(
    client_id: &str,
    device_id: &str,
    client_eph_pub: &[u8; P256_UNCOMPRESSED_PUB_LEN],
    server_eph_pub: &[u8; P256_UNCOMPRESSED_PUB_LEN],
    client_nonce: &[u8; RANDOM_NONCE_LEN],
    server_nonce: &[u8; RANDOM_NONCE_LEN],
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"nectada-v2-transcript|");
    hasher.update(client_id.as_bytes());
    hasher.update(b"|");
    hasher.update(device_id.as_bytes());
    hasher.update(b"|");
    hasher.update(client_eph_pub);
    hasher.update(server_eph_pub);
    hasher.update(client_nonce);
    hasher.update(server_nonce);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Full HKDF-SHA256 derived session key material.
#[derive(Clone)]
pub struct SessionKeys {
    pub transcript_hash: [u8; 32],
    pub client_proof_key: [u8; KEY_LEN],
    pub server_proof_key: [u8; KEY_LEN],
    pub ctrl_c2s_key: [u8; KEY_LEN],
    pub ctrl_s2c_key: [u8; KEY_LEN],
    pub media_c2s_key: [u8; KEY_LEN],
    pub media_s2c_key: [u8; KEY_LEN],
    pub session_id: u32,
    pub next_psk: [u8; KEY_LEN],
}

impl SessionKeys {
    pub fn derive(
        ecdh_shared: &[u8; 32],
        credential: &[u8; KEY_LEN],
        transcript_hash: [u8; 32],
    ) -> Self {
        let mut ikm = [0u8; 64];
        ikm[..32].copy_from_slice(ecdh_shared);
        ikm[32..].copy_from_slice(credential);

        let hk = Hkdf::<Sha256>::new(Some(&transcript_hash), &ikm);

        let expand32 = |info: &[u8]| -> [u8; 32] {
            let mut k = [0u8; 32];
            hk.expand(info, &mut k)
                .expect("HKDF-SHA256 32-byte expand cannot fail");
            k
        };

        let client_proof_key = expand32(b"nectada-v2-client-proof");
        let server_proof_key = expand32(b"nectada-v2-server-proof");
        let ctrl_c2s_key = expand32(b"nectada-v2-ctrl-c2s");
        let ctrl_s2c_key = expand32(b"nectada-v2-ctrl-s2c");
        let media_c2s_key = expand32(b"nectada-v2-media-c2s");
        let media_s2c_key = expand32(b"nectada-v2-media-s2c");
        let next_psk = expand32(b"nectada-v2-psk");

        let mut sid_bytes = [0u8; 4];
        hk.expand(b"nectada-v2-session-id", &mut sid_bytes)
            .expect("HKDF-SHA256 4-byte expand cannot fail");
        let session_id = u32::from_le_bytes(sid_bytes);

        Self {
            transcript_hash,
            client_proof_key,
            server_proof_key,
            ctrl_c2s_key,
            ctrl_s2c_key,
            media_c2s_key,
            media_s2c_key,
            session_id,
            next_psk,
        }
    }

    pub fn client_proof(&self) -> [u8; 32] {
        compute_proof(&self.client_proof_key, &self.transcript_hash, b"client")
    }

    pub fn server_proof(&self) -> [u8; 32] {
        compute_proof(&self.server_proof_key, &self.transcript_hash, b"server")
    }

    pub fn verify_client_proof(&self, candidate: &[u8]) -> Result<(), CryptoError> {
        let expected = self.client_proof();
        if candidate.len() == 32 && expected.ct_eq(candidate).into() {
            Ok(())
        } else {
            Err(CryptoError::AuthFailed)
        }
    }

    pub fn verify_server_proof(&self, candidate: &[u8]) -> Result<(), CryptoError> {
        let expected = self.server_proof();
        if candidate.len() == 32 && expected.ct_eq(candidate).into() {
            Ok(())
        } else {
            Err(CryptoError::AuthFailed)
        }
    }
}

pub fn compute_proof(key: &[u8; 32], transcript_hash: &[u8; 32], label: &[u8]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC key size valid");
    mac.update(transcript_hash);
    mac.update(label);
    let res = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&res);
    out
}

/// Stateful AES-256-GCM stream cipher for Control TCP frames (one direction).
pub struct ControlCipher {
    cipher: Aes256Gcm,
    session_id: u32,
    direction: u8,
    seq: u64,
}

impl ControlCipher {
    pub fn new(key: &[u8; KEY_LEN], session_id: u32, direction: u8) -> Self {
        Self {
            cipher: Aes256Gcm::new_from_slice(key).expect("32-byte AES-256 key"),
            session_id,
            direction,
            seq: 0,
        }
    }

    fn make_nonce(&self, seq: u64) -> [u8; NONCE_LEN] {
        let mut n = [0u8; NONCE_LEN];
        n[0..4].copy_from_slice(&self.session_id.to_le_bytes());
        n[4] = self.direction;
        let seq_le = seq.to_le_bytes();
        n[5..12].copy_from_slice(&seq_le[0..7]);
        n
    }

    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
        if self.seq >= (1u64 << 56) - 1 {
            return Err(CryptoError::SequenceExhausted);
        }
        let seq = self.seq;
        let nonce_bytes = self.make_nonce(seq);
        let aad = seq.to_le_bytes();
        let ct = self
            .cipher
            .encrypt(
                &Nonce::from(nonce_bytes),
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| CryptoError::EncryptFailed)?;
        self.seq += 1;
        Ok(ct)
    }

    pub fn decrypt(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, CryptoError> {
        if self.seq >= (1u64 << 56) - 1 {
            return Err(CryptoError::SequenceExhausted);
        }
        if ciphertext.len() < GCM_TAG_LEN {
            return Err(CryptoError::DecryptFailed);
        }
        let seq = self.seq;
        let nonce_bytes = self.make_nonce(seq);
        let aad = seq.to_le_bytes();
        let pt = self
            .cipher
            .decrypt(
                &Nonce::from(nonce_bytes),
                Payload {
                    msg: ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| CryptoError::DecryptFailed)?;
        self.seq += 1;
        Ok(pt)
    }
}

/// 64-packet sliding-window anti-replay filter for UDP/TCP media streams.
#[derive(Debug, Default, Clone)]
pub struct ReplayWindow {
    initialized: bool,
    max_seq: u32,
    bitmap: u64,
}

impl ReplayWindow {
    pub fn check_and_record(&mut self, seq: u32) -> Result<(), CryptoError> {
        if !self.initialized {
            self.initialized = true;
            self.max_seq = seq;
            self.bitmap = 1;
            return Ok(());
        }
        if seq == self.max_seq {
            return Err(CryptoError::ReplayDetected(seq));
        }
        // Treat sequences ahead of max_seq (within half u32 space) as advancing the window.
        let ahead = seq.wrapping_sub(self.max_seq);
        if ahead < 0x8000_0000 {
            if ahead >= 64 {
                self.bitmap = 1;
            } else {
                self.bitmap = (self.bitmap << ahead) | 1;
            }
            self.max_seq = seq;
            Ok(())
        } else {
            let behind = self.max_seq.wrapping_sub(seq);
            if behind >= 64 {
                return Err(CryptoError::ReplayDetected(seq));
            }
            let bit = 1u64 << behind;
            if (self.bitmap & bit) != 0 {
                return Err(CryptoError::ReplayDetected(seq));
            }
            self.bitmap |= bit;
            Ok(())
        }
    }
}

/// AES-256-GCM cipher for NectAda media packets (cleartext 16B `MediaHeader` as AAD + encrypted payload + 16B tag).
pub struct MediaCipher {
    tx_cipher: Aes256Gcm,
    rx_cipher: Aes256Gcm,
    session_id: u32,
    tx_dir: u8,
    rx_dir: u8,
    replay_windows: [ReplayWindow; 8],
}

impl MediaCipher {
    /// Create client-side (PC) media cipher (`tx = C2S`, `rx = S2C`).
    pub fn new_client(keys: &SessionKeys) -> Self {
        Self::new_inner(
            &keys.media_c2s_key,
            &keys.media_s2c_key,
            keys.session_id,
            DIR_CLIENT_TO_SERVER,
            DIR_SERVER_TO_CLIENT,
        )
    }

    /// Create server-side (Android) media cipher (`tx = S2C`, `rx = C2S`).
    pub fn new_server(keys: &SessionKeys) -> Self {
        Self::new_inner(
            &keys.media_s2c_key,
            &keys.media_c2s_key,
            keys.session_id,
            DIR_SERVER_TO_CLIENT,
            DIR_CLIENT_TO_SERVER,
        )
    }

    fn new_inner(
        tx_key: &[u8; KEY_LEN],
        rx_key: &[u8; KEY_LEN],
        session_id: u32,
        tx_dir: u8,
        rx_dir: u8,
    ) -> Self {
        Self {
            tx_cipher: Aes256Gcm::new_from_slice(tx_key).expect("32-byte AES-256 key"),
            rx_cipher: Aes256Gcm::new_from_slice(rx_key).expect("32-byte AES-256 key"),
            session_id,
            tx_dir,
            rx_dir,
            replay_windows: Default::default(),
        }
    }

    pub fn session_id(&self) -> u32 {
        self.session_id
    }

    fn make_media_nonce(session_id: u32, direction: u8, stream_id: StreamId, seq: u32) -> [u8; NONCE_LEN] {
        let mut n = [0u8; NONCE_LEN];
        n[0..4].copy_from_slice(&session_id.to_le_bytes());
        n[4] = direction;
        n[5] = stream_id as u8;
        n[6] = 0;
        n[7] = 0;
        n[8..12].copy_from_slice(&seq.to_le_bytes());
        n
    }

    /// Seal a media packet: outputs `[16B MediaHeader][encrypted payload + 16B GCM tag]`.
    pub fn seal_packet(&self, header: &MediaHeader, plaintext_payload: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let hdr_bytes = header.to_bytes();
        let nonce_bytes = Self::make_media_nonce(self.session_id, self.tx_dir, header.stream_id, header.seq);
        let ct = self
            .tx_cipher
            .encrypt(
                &Nonce::from(nonce_bytes),
                Payload {
                    msg: plaintext_payload,
                    aad: &hdr_bytes,
                },
            )
            .map_err(|_| CryptoError::EncryptFailed)?;
        let mut out = Vec::with_capacity(MEDIA_HEADER_LEN + ct.len());
        out.extend_from_slice(&hdr_bytes);
        out.extend_from_slice(&ct);
        Ok(out)
    }

    /// Seal an already-built raw wire packet (`[16B MediaHeader][plaintext payload]`).
    pub fn seal_raw_packet(&self, raw_packet: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let header = MediaHeader::decode(raw_packet).map_err(|_| CryptoError::PacketTooShort)?;
        self.seal_packet(&header, &raw_packet[MEDIA_HEADER_LEN..])
    }

    /// Seal a media packet in place with zero heap allocations when `buf` has >= 16 bytes
    /// of spare capacity. `buf` must contain `[16B MediaHeader][plaintext]`; after success,
    /// `buf` holds `[16B MediaHeader][ciphertext][16B GCM tag]`.
    pub fn seal_in_place(&self, buf: &mut Vec<u8>) -> Result<(), CryptoError> {
        self.seal_in_place_at(buf, 0)?;
        Ok(())
    }

    /// Seal a media packet in place starting at `header_offset` (e.g. `2` for a 2-byte TCP
    /// length prefix). `buf[header_offset..]` must contain `[16B MediaHeader][plaintext]`.
    /// Appends the 16-byte GCM tag to `buf` and returns the sealed packet length
    /// (`buf.len() - header_offset`).
    pub fn seal_in_place_at(
        &self,
        buf: &mut Vec<u8>,
        header_offset: usize,
    ) -> Result<usize, CryptoError> {
        if buf.len() < header_offset + MEDIA_HEADER_LEN {
            return Err(CryptoError::PacketTooShort);
        }
        let header =
            MediaHeader::decode(&buf[header_offset..]).map_err(|_| CryptoError::PacketTooShort)?;
        let nonce_bytes =
            Self::make_media_nonce(self.session_id, self.tx_dir, header.stream_id, header.seq);
        let (_, packet_slice) = buf.split_at_mut(header_offset);
        let (aad, payload) = packet_slice.split_at_mut(MEDIA_HEADER_LEN);
        let tag = self
            .tx_cipher
            .encrypt_in_place_detached(&Nonce::from(nonce_bytes), aad, payload)
            .map_err(|_| CryptoError::EncryptFailed)?;
        buf.extend_from_slice(&tag[..]);
        Ok(buf.len() - header_offset)
    }

    /// Verify and decrypt an authenticated media packet in place with zero heap allocations,
    /// enforcing the anti-replay window. On success returns `(header, plaintext_len)` where
    /// decrypted plaintext sits in `buf[MEDIA_HEADER_LEN..MEDIA_HEADER_LEN + plaintext_len]`.
    pub fn open_in_place(&mut self, buf: &mut [u8]) -> Result<(MediaHeader, usize), CryptoError> {
        if buf.len() < MEDIA_HEADER_LEN + GCM_TAG_LEN {
            return Err(CryptoError::PacketTooShort);
        }
        let header = MediaHeader::decode(buf).map_err(|_| CryptoError::PacketTooShort)?;
        let ct_end = buf.len() - GCM_TAG_LEN;
        let pt_len = ct_end - MEDIA_HEADER_LEN;
        let mut tag_bytes = [0u8; GCM_TAG_LEN];
        tag_bytes.copy_from_slice(&buf[ct_end..]);

        let nonce_bytes =
            Self::make_media_nonce(self.session_id, self.rx_dir, header.stream_id, header.seq);
        let (aad, rest) = buf.split_at_mut(MEDIA_HEADER_LEN);
        let payload = &mut rest[..pt_len];

        // Authenticate & decrypt FIRST before recording seq in replay window so forged packets cannot poison it!
        self.rx_cipher
            .decrypt_in_place_detached(
                &Nonce::from(nonce_bytes),
                aad,
                payload,
                &Tag::from(tag_bytes),
            )
            .map_err(|_| CryptoError::DecryptFailed)?;

        let idx = (header.stream_id as usize).min(self.replay_windows.len() - 1);
        self.replay_windows[idx].check_and_record(header.seq)?;

        Ok((header, pt_len))
    }

    /// Verify and decrypt an authenticated media packet, enforcing the anti-replay window.
    pub fn open_packet(&mut self, wire_packet: &[u8]) -> Result<(MediaHeader, Vec<u8>), CryptoError> {
        if wire_packet.len() < MEDIA_HEADER_LEN + GCM_TAG_LEN {
            return Err(CryptoError::PacketTooShort);
        }
        let header = MediaHeader::decode(wire_packet).map_err(|_| CryptoError::PacketTooShort)?;
        let hdr_bytes = &wire_packet[..MEDIA_HEADER_LEN];
        let ct = &wire_packet[MEDIA_HEADER_LEN..];
        let nonce_bytes = Self::make_media_nonce(self.session_id, self.rx_dir, header.stream_id, header.seq);

        // Authenticate & decrypt FIRST before recording seq in replay window so forged packets cannot poison it!
        let pt = self
            .rx_cipher
            .decrypt(
                &Nonce::from(nonce_bytes),
                Payload {
                    msg: ct,
                    aad: hdr_bytes,
                },
            )
            .map_err(|_| CryptoError::DecryptFailed)?;

        let idx = (header.stream_id as usize).min(self.replay_windows.len() - 1);
        self.replay_windows[idx].check_and_record(header.seq)?;

        Ok((header, pt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flags;

    #[test]
    fn ecdh_handshake_and_mutual_proofs_succeed() {
        let client_kp = EphemeralKeyPair::generate();
        let server_kp = EphemeralKeyPair::generate();
        let c_pub = *client_kp.public_bytes();
        let s_pub = *server_kp.public_bytes();
        let c_nonce = random_bytes::<16>();
        let s_nonce = random_bytes::<16>();

        let c_shared = client_kp.diffie_hellman(&s_pub).unwrap();
        let s_shared = server_kp.diffie_hellman(&c_pub).unwrap();
        assert_eq!(c_shared, s_shared);

        let cred_c = derive_pin_credential("482917", "dev-01", &s_nonce);
        let cred_s = derive_pin_credential("482917", "dev-01", &s_nonce);
        assert_eq!(cred_c, cred_s);

        let th = compute_transcript_hash("pc-01", "dev-01", &c_pub, &s_pub, &c_nonce, &s_nonce);
        let keys_c = SessionKeys::derive(&c_shared, &cred_c, th);
        let keys_s = SessionKeys::derive(&s_shared, &cred_s, th);

        assert_eq!(keys_c.session_id, keys_s.session_id);
        assert_eq!(keys_c.next_psk, keys_s.next_psk);
        assert!(keys_s.verify_client_proof(&keys_c.client_proof()).is_ok());
        assert!(keys_c.verify_server_proof(&keys_s.server_proof()).is_ok());

        // Wrong PIN fails mutual proof
        let bad_cred = derive_pin_credential("000000", "dev-01", &s_nonce);
        let bad_keys = SessionKeys::derive(&c_shared, &bad_cred, th);
        assert_eq!(
            keys_s.verify_client_proof(&bad_keys.client_proof()),
            Err(CryptoError::AuthFailed)
        );
    }

    #[test]
    fn control_cipher_encrypts_and_detects_tampering() {
        let key = [0x42u8; 32];
        let mut tx = ControlCipher::new(&key, 0x11223344, DIR_CLIENT_TO_SERVER);
        let mut rx = ControlCipher::new(&key, 0x11223344, DIR_CLIENT_TO_SERVER);

        let ct1 = tx.encrypt(b"{\"type\":\"heartbeat\",\"timestamp_us\":1}").unwrap();
        let ct2 = tx.encrypt(b"{\"type\":\"request_keyframe\"}").unwrap();
        assert_ne!(ct1, ct2);

        // Out-of-order decryption fails (strict stream seq)
        assert_eq!(rx.decrypt(&ct2), Err(CryptoError::DecryptFailed));

        let pt1 = rx.decrypt(&ct1).unwrap();
        assert_eq!(pt1, b"{\"type\":\"heartbeat\",\"timestamp_us\":1}");

        let mut tampered = ct2.clone();
        tampered[0] ^= 0x01;
        assert_eq!(rx.decrypt(&tampered), Err(CryptoError::DecryptFailed));
        assert_eq!(rx.decrypt(&ct2).unwrap(), b"{\"type\":\"request_keyframe\"}");
    }

    #[test]
    fn media_cipher_seals_verifies_aad_and_blocks_replays() {
        let th = [0xAAu8; 32];
        let keys = SessionKeys::derive(&[0x11u8; 32], &[0x22u8; 32], th);
        let client = MediaCipher::new_client(&keys);
        let mut server = MediaCipher::new_server(&keys);

        let hdr = MediaHeader {
            stream_id: StreamId::SpeakerPcm,
            flags: flags::STEREO | flags::PCM_24BIT,
            seq: 10,
            timestamp_us: 9999,
        };
        let wire = client.seal_packet(&hdr, b"audio-pcm-frame").unwrap();
        assert_eq!(wire.len(), MEDIA_HEADER_LEN + b"audio-pcm-frame".len() + GCM_TAG_LEN);

        // Tampering with header flags (AAD) must fail decryption without poisoning replay window!
        let mut tampered = wire.clone();
        tampered[3] ^= 0xFF;
        assert_eq!(server.open_packet(&tampered), Err(CryptoError::DecryptFailed));

        // Authentic packet succeeds
        let (dec_hdr, pt) = server.open_packet(&wire).unwrap();
        assert_eq!(dec_hdr, hdr);
        assert_eq!(pt, b"audio-pcm-frame");

        // Replaying the exact same packet is rejected
        assert_eq!(server.open_packet(&wire), Err(CryptoError::ReplayDetected(10)));

        // Out-of-order earlier packet (within 64-packet window) succeeds once, then rejected
        let hdr_prev = MediaHeader { seq: 8, ..hdr };
        let wire_prev = client.seal_packet(&hdr_prev, b"earlier").unwrap();
        assert_eq!(server.open_packet(&wire_prev).unwrap().1, b"earlier");
        assert_eq!(server.open_packet(&wire_prev), Err(CryptoError::ReplayDetected(8)));
    }

    #[test]
    fn deterministic_cross_platform_test_vector() {
        // Fixed vector verified identically in Android NectAdaCryptoTest.kt
        let ecdh = [0x11u8; 32];
        let cred = derive_pin_credential("123456", "device-abc", &[0x22u8; 16]);
        let mut c_pub = [0x33u8; 65];
        c_pub[0] = 0x04;
        let mut s_pub = [0x44u8; 65];
        s_pub[0] = 0x04;
        let th = compute_transcript_hash("client-xyz", "device-abc", &c_pub, &s_pub, &[0x55u8; 16], &[0x22u8; 16]);
        let keys = SessionKeys::derive(&ecdh, &cred, th);
        let client = MediaCipher::new_client(&keys);
        let hdr = MediaHeader {
            stream_id: StreamId::SpeakerPcm,
            flags: flags::STEREO,
            seq: 1,
            timestamp_us: 123456,
        };
        let sealed = client.seal_packet(&hdr, b"hello-nectada").unwrap();
        let mut server = MediaCipher::new_server(&keys);
        assert_eq!(server.open_packet(&sealed).unwrap().1, b"hello-nectada");
        // Print hex when run with --nocapture for cross-platform verification
        let proof_hex: String = keys.client_proof().iter().map(|b| format!("{b:02x}")).collect();
        let sealed_hex: String = sealed.iter().map(|b| format!("{b:02x}")).collect();
        let mut ctrl_tx = ControlCipher::new(&keys.ctrl_c2s_key, keys.session_id, DIR_CLIENT_TO_SERVER);
        let ctrl_ct = ctrl_tx.encrypt(b"{\"type\":\"request_keyframe\"}").unwrap();
        let ctrl_hex: String = ctrl_ct.iter().map(|b| format!("{b:02x}")).collect();
        println!("VECTOR_SID={}", keys.session_id);
        println!("VECTOR_PROOF={proof_hex}");
        println!("VECTOR_SEALED={sealed_hex}");
        println!("VECTOR_CTRL={ctrl_hex}");
        assert_eq!(proof_hex.len(), 64);
        assert_eq!(sealed_hex.len(), (16 + 13 + 16) * 2);
    }

    #[test]
    fn media_cipher_in_place_matches_allocating_methods_byte_for_byte() {
        let th = [0xBBu8; 32];
        let keys = SessionKeys::derive(&[0x19u8; 32], &[0x28u8; 32], th);
        let client = MediaCipher::new_client(&keys);
        let mut server_alloc = MediaCipher::new_server(&keys);
        let mut server_inplace = MediaCipher::new_server(&keys);

        let hdr = MediaHeader {
            stream_id: StreamId::SpeakerPcm,
            flags: flags::STEREO | flags::PCM_24BIT,
            seq: 42,
            timestamp_us: 777_888,
        };
        let plaintext = b"zero-alloc-aead-audio-payload-192-frames";

        // Compare seal_packet vs seal_in_place byte-for-byte
        let wire_alloc = client.seal_packet(&hdr, plaintext).unwrap();

        let mut wire_inplace = Vec::with_capacity(MEDIA_HEADER_LEN + plaintext.len() + GCM_TAG_LEN);
        wire_inplace.extend_from_slice(&hdr.to_bytes());
        wire_inplace.extend_from_slice(plaintext);
        let cap_before = wire_inplace.capacity();
        client.seal_in_place(&mut wire_inplace).unwrap();
        assert_eq!(wire_inplace.capacity(), cap_before, "seal_in_place must not reallocate");
        assert_eq!(wire_inplace, wire_alloc);

        // Compare seal_in_place_at(2) with a 2-byte prefix
        let mut framed = Vec::with_capacity(2 + MEDIA_HEADER_LEN + plaintext.len() + GCM_TAG_LEN);
        framed.extend_from_slice(&[0u8; 2]);
        framed.extend_from_slice(&hdr.to_bytes());
        framed.extend_from_slice(plaintext);
        let framed_cap = framed.capacity();
        let sealed_len = client.seal_in_place_at(&mut framed, 2).unwrap();
        assert_eq!(framed.capacity(), framed_cap);
        assert_eq!(sealed_len, wire_alloc.len());
        assert_eq!(&framed[2..], wire_alloc.as_slice());

        // Tampered AAD fails without poisoning replay window
        let mut tampered = wire_inplace.clone();
        tampered[3] ^= 0x04;
        assert_eq!(
            server_inplace.open_in_place(&mut tampered),
            Err(CryptoError::DecryptFailed)
        );

        // Decrypt both paths and verify exact plaintext + header parity
        let (hdr_a, pt_a) = server_alloc.open_packet(&wire_alloc).unwrap();
        let mut rx_buf = wire_inplace.clone();
        let (hdr_i, pt_len) = server_inplace.open_in_place(&mut rx_buf).unwrap();
        assert_eq!(hdr_i, hdr_a);
        assert_eq!(pt_len, plaintext.len());
        assert_eq!(&rx_buf[MEDIA_HEADER_LEN..MEDIA_HEADER_LEN + pt_len], pt_a.as_slice());

        // Replay rejected by open_in_place
        let mut replay_buf = wire_inplace.clone();
        assert_eq!(
            server_inplace.open_in_place(&mut replay_buf),
            Err(CryptoError::ReplayDetected(42))
        );

        // Empty payload (e.g., Pong) works in place
        let pong_hdr = MediaHeader {
            stream_id: StreamId::Pong,
            flags: 0,
            seq: 7,
            timestamp_us: 1234,
        };
        let mut pong_buf = Vec::with_capacity(MEDIA_HEADER_LEN + GCM_TAG_LEN);
        pong_buf.extend_from_slice(&pong_hdr.to_bytes());
        client.seal_in_place(&mut pong_buf).unwrap();
        assert_eq!(pong_buf, client.seal_packet(&pong_hdr, &[]).unwrap());
        let (dec_pong, dec_len) = server_inplace.open_in_place(&mut pong_buf).unwrap();
        assert_eq!(dec_pong, pong_hdr);
        assert_eq!(dec_len, 0);
    }

    #[test]
    fn media_cipher_hid_input_stream_seals_opens_and_rejects_replays() {
        let th = [0xCCu8; 32];
        let keys = SessionKeys::derive(&[0x31u8; 32], &[0x42u8; 32], th);
        let server_tx = MediaCipher::new_server(&keys);
        let mut client_rx = MediaCipher::new_client(&keys);

        // Send seq=5 on Pong first, then seq=5 on HidInput to confirm independent replay windows.
        let pong_hdr = MediaHeader {
            stream_id: StreamId::Pong,
            flags: 0,
            seq: 5,
            timestamp_us: 1000,
        };
        let pong_wire = server_tx.seal_packet(&pong_hdr, &[]).unwrap();
        assert_eq!(client_rx.open_packet(&pong_wire).unwrap().0, pong_hdr);

        let hid_ev = crate::HidEvent::MouseMove { dx: -12, dy: 34 };
        let hid_payload = hid_ev.encode();
        let hid_hdr = MediaHeader {
            stream_id: StreamId::HidInput,
            flags: 0,
            seq: 5,
            timestamp_us: 2000,
        };
        let hid_wire = server_tx.seal_packet(&hid_hdr, &hid_payload).unwrap();
        let (dec_hdr, dec_pt) = client_rx.open_packet(&hid_wire).unwrap();
        assert_eq!(dec_hdr, hid_hdr);
        assert_eq!(crate::HidEvent::decode(&dec_pt), Ok(hid_ev));

        // Exact replay on HidInput must be rejected
        assert_eq!(
            client_rx.open_packet(&hid_wire),
            Err(CryptoError::ReplayDetected(5))
        );

        // In-place open on seq=6 succeeds once, then replay rejected
        let hid_hdr2 = MediaHeader {
            seq: 6,
            ..hid_hdr
        };
        let mut wire2 = Vec::with_capacity(MEDIA_HEADER_LEN + hid_payload.len() + GCM_TAG_LEN);
        wire2.extend_from_slice(&hid_hdr2.to_bytes());
        wire2.extend_from_slice(&hid_payload);
        server_tx.seal_in_place(&mut wire2).unwrap();
        let mut replay2 = wire2.clone();

        let (dec_hdr2, pt_len2) = client_rx.open_in_place(&mut wire2).unwrap();
        assert_eq!(dec_hdr2, hid_hdr2);
        assert_eq!(pt_len2, hid_payload.len());
        assert_eq!(
            &wire2[MEDIA_HEADER_LEN..MEDIA_HEADER_LEN + pt_len2],
            &hid_payload
        );
        assert_eq!(
            client_rx.open_in_place(&mut replay2),
            Err(CryptoError::ReplayDetected(6))
        );
    }

    #[test]
    fn media_cipher_display_video_stream_has_independent_replay_window() {
        let th = [0xDDu8; 32];
        let keys = SessionKeys::derive(&[0x51u8; 32], &[0x62u8; 32], th);
        let client_tx = MediaCipher::new_client(&keys);
        let mut server_rx = MediaCipher::new_server(&keys);

        // Send seq=10 on HidInput first, then seq=10 on DisplayVideo to verify slot 7 is independent of slot 6.
        let hid_hdr = MediaHeader {
            stream_id: StreamId::HidInput,
            flags: 0,
            seq: 10,
            timestamp_us: 1000,
        };
        let hid_wire = client_tx
            .seal_packet(&hid_hdr, &crate::HidEvent::ReleaseAll.encode())
            .unwrap();
        assert_eq!(server_rx.open_packet(&hid_wire).unwrap().0, hid_hdr);

        let disp_payload = b"\x00\x00\x00\x01\x67\x42\x00\x28\x00\x00\x00\x01\x65\x88";
        let disp_hdr = MediaHeader {
            stream_id: StreamId::DisplayVideo,
            flags: flags::END_OR_KEYFRAME,
            seq: 10,
            timestamp_us: 16_667,
        };
        let disp_wire = client_tx.seal_packet(&disp_hdr, disp_payload).unwrap();
        let (dec_hdr, dec_pt) = server_rx.open_packet(&disp_wire).unwrap();
        assert_eq!(dec_hdr, disp_hdr);
        assert_eq!(dec_pt.as_slice(), disp_payload.as_slice());

        // Exact replay on DisplayVideo rejected
        assert_eq!(
            server_rx.open_packet(&disp_wire),
            Err(CryptoError::ReplayDetected(10))
        );

        // seal_in_place_at(4) for 4-byte TCP length prefix on :49203 works cleanly
        let disp_hdr2 = MediaHeader {
            seq: 11,
            timestamp_us: 33_333,
            ..disp_hdr
        };
        let mut framed = Vec::with_capacity(4 + MEDIA_HEADER_LEN + disp_payload.len() + GCM_TAG_LEN);
        framed.extend_from_slice(&[0u8; 4]);
        framed.extend_from_slice(&disp_hdr2.to_bytes());
        framed.extend_from_slice(disp_payload);
        let sealed_len = client_tx.seal_in_place_at(&mut framed, 4).unwrap();
        assert_eq!(sealed_len, MEDIA_HEADER_LEN + disp_payload.len() + GCM_TAG_LEN);
        let (dec_hdr2, pt_len2) = server_rx.open_in_place(&mut framed[4..]).unwrap();
        assert_eq!(dec_hdr2, disp_hdr2);
        assert_eq!(pt_len2, disp_payload.len());
        assert_eq!(
            &framed[4 + MEDIA_HEADER_LEN..4 + MEDIA_HEADER_LEN + pt_len2],
            disp_payload
        );
    }
}
