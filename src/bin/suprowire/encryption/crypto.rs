//! sw1. Both signatures cover the same framed routing information, identities,
//! both HPKE capsules and the encrypted content. Verify before decapsulation.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305,
    aead::{Aead, Payload},
};
use ed25519_dalek as ed;
use hpke::{
    Deserializable, Kem, OpModeR, OpModeS, Serializable, aead::ChaCha20Poly1305, kdf::KdfShake256,
    kem::XWingRejectNonContrib as Hybrid,
};
use ml_dsa::{Keypair, MlDsa65, Signer, Verifier};
use suprowire::{Error, Result};
use zeroize::Zeroizing;

const SUITE: &[u8] = b"SuproWire/sw1/XWing-SHAKE256-ChaCha20Poly1305/ML-DSA-65+Ed25519\0";
const KEM_PK: usize = 1216;
const ED_OFFSET: usize = KEM_PK + 1952;
const PK_BYTES: usize = ED_OFFSET + 32;
const ENCAP: usize = 1120;
const WRAP: usize = ENCAP + 32 + 16;
const SIG: usize = 3309 + 64;

pub fn invalid() -> Error {
    Error::local(
        "unverified_message",
        "SuproWire could not authenticate the encrypted data.",
    )
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes)
        .map_err(|_| Error::local("entropy", "Secure randomness is unavailable."))?;
    Ok(bytes)
}

pub fn bytes<const N: usize>(encoded: &str) -> Result<[u8; N]> {
    B64.decode(encoded)
        .map_err(|_| invalid())?
        .try_into()
        .map_err(|_| invalid())
}

pub type Secret = Zeroizing<[u8; 96]>;

pub struct Identity {
    pub public: String,
    kem: <Hybrid as Kem>::PrivateKey,
    pq: ml_dsa::SigningKey<MlDsa65>,
    ed: ed::SigningKey,
}

impl Identity {
    pub fn from_secret(secret: &Secret) -> Result<Self> {
        // Three independent random seeds, unrelated to the HTTP credential.
        let kem = <Hybrid as Kem>::PrivateKey::from_bytes(&secret[..32]).map_err(|_| invalid())?;
        let pq = ml_dsa::SigningKey::<MlDsa65>::from_seed(secret[32..64].try_into().unwrap());
        let ed = ed::SigningKey::from_bytes(secret[64..].try_into().unwrap());
        let mut pk = Vec::with_capacity(PK_BYTES);
        pk.extend_from_slice(&Hybrid::sk_to_pk(&kem).to_bytes());
        pk.extend_from_slice(&pq.verifying_key().encode());
        pk.extend_from_slice(ed.verifying_key().as_bytes());
        Ok(Self {
            public: B64.encode(pk),
            kem,
            pq,
            ed,
        })
    }
}

fn kem_key(pk: &[u8]) -> Result<<Hybrid as Kem>::PublicKey> {
    <Hybrid as Kem>::PublicKey::from_bytes(&pk[..KEM_PK]).map_err(|_| invalid())
}

fn ed_key(pk: &[u8]) -> Result<ed::VerifyingKey> {
    let key =
        ed::VerifyingKey::from_bytes(pk[ED_OFFSET..].try_into().unwrap()).map_err(|_| invalid())?;
    if key.is_weak() {
        return Err(invalid());
    }
    Ok(key)
}

pub fn validate(encoded: &str) -> Result<()> {
    let pk = bytes::<PK_BYTES>(encoded)?;
    kem_key(&pk)?;
    ed_key(&pk)?;
    Ok(())
}

fn context(from: &str, to: &str, route: &[u8]) -> Vec<u8> {
    // Fixed-size canonical base64url identities, followed by a JSON array.
    [SUITE, from.as_bytes(), to.as_bytes(), route].concat()
}

pub fn seal(me: &Identity, peer: &str, route: &[u8], clear: &[u8]) -> Result<String> {
    let aad = context(&me.public, peer, route);
    let key = Zeroizing::new(random::<32>()?);
    let nonce = random::<24>()?;
    let mut packet = Vec::with_capacity(2 * WRAP + 24 + clear.len() + 16 + SIG);
    for pk in [&*me.public, peer] {
        let (enc, wrapped) = hpke::single_shot_seal::<ChaCha20Poly1305, KdfShake256, Hybrid>(
            &OpModeS::Base,
            &kem_key(&bytes::<PK_BYTES>(pk)?)?,
            SUITE,
            key.as_ref(),
            &aad,
        )
        .map_err(|_| invalid())?;
        packet.extend_from_slice(&enc.to_bytes());
        packet.extend_from_slice(&wrapped);
    }
    packet.extend_from_slice(&nonce);
    let ct = XChaCha20Poly1305::new((&*key).into())
        .encrypt(
            &nonce.into(),
            Payload {
                msg: clear,
                aad: &aad,
            },
        )
        .map_err(|_| invalid())?;
    packet.extend_from_slice(&ct);
    let signed = [aad.as_slice(), packet.as_slice()].concat();
    let pq: ml_dsa::Signature<MlDsa65> = me.pq.try_sign(&signed).map_err(|_| invalid())?;
    let ed: ed::Signature = me.ed.sign(&signed);
    packet.extend_from_slice(&pq.encode());
    packet.extend_from_slice(&ed.to_bytes());
    Ok(format!("sw1.{}.{peer}.{}", me.public, B64.encode(packet)))
}

pub struct Envelope<'a> {
    pub from: &'a str,
    pub to: &'a str,
    data: &'a str,
}

impl<'a> Envelope<'a> {
    pub fn parse(body: &'a str) -> Result<Self> {
        let mut fields = body.split('.');
        let (Some("sw1"), Some(from), Some(to), Some(data), None) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return Err(invalid());
        };
        if from == to
            || from.len() != 4267
            || to.len() != 4267
            || !(7600..=150000).contains(&data.len())
        {
            return Err(invalid());
        }
        Ok(Self { from, to, data })
    }

    pub fn open(&self, me: &Identity, route: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let offset = if me.public == self.from {
            0
        } else if me.public == self.to {
            WRAP
        } else {
            return Err(invalid());
        };
        let pk = bytes::<PK_BYTES>(self.from)?;
        let packet = B64.decode(self.data).map_err(|_| invalid())?;
        if packet.len() < 2 * WRAP + 24 + 16 + SIG {
            return Err(invalid());
        }
        let (payload, sig) = packet.split_at(packet.len() - SIG);
        let (pq, ed) = sig.split_at(SIG - 64);
        let aad = context(self.from, self.to, route);
        let signed = [aad.as_slice(), payload].concat();
        ed_key(&pk)?
            .verify_strict(
                &signed,
                &ed::Signature::try_from(ed).map_err(|_| invalid())?,
            )
            .map_err(|_| invalid())?;
        let vk = ml_dsa::VerifyingKey::<MlDsa65>::decode(pk[KEM_PK..ED_OFFSET].try_into().unwrap());
        vk.verify(
            &signed,
            &ml_dsa::Signature::try_from(pq).map_err(|_| invalid())?,
        )
        .map_err(|_| invalid())?;
        let (enc, ct) = payload[offset..offset + WRAP].split_at(ENCAP);
        let enc = <Hybrid as Kem>::EncappedKey::from_bytes(enc).map_err(|_| invalid())?;
        let key = Zeroizing::new(
            hpke::single_shot_open::<ChaCha20Poly1305, KdfShake256, Hybrid>(
                &OpModeR::Base,
                &me.kem,
                &enc,
                SUITE,
                ct,
                &aad,
            )
            .map_err(|_| invalid())?,
        );
        let (nonce, ct) = payload[2 * WRAP..].split_at(24);
        XChaCha20Poly1305::new_from_slice(&key)
            .map_err(|_| invalid())?
            .decrypt(nonce.try_into().unwrap(), Payload { msg: ct, aad: &aad })
            .map(Zeroizing::new)
            .map_err(|_| invalid())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_parties_only_and_both_signatures_required() {
        let identity = |b| Identity::from_secret(&Secret::new([b; 96])).unwrap();
        let alice = identity(1);
        let bob = identity(2);
        let other = identity(3);
        let text = b"Private";
        let wire = seal(&alice, &bob.public, b"route", text).unwrap();
        assert_ne!(wire, seal(&alice, &bob.public, b"route", text).unwrap());
        let msg = Envelope::parse(&wire).unwrap();
        for me in [&alice, &bob] {
            assert_eq!(msg.open(me, b"route").unwrap().as_slice(), text);
            assert!(msg.open(me, b"other").is_err());
        }
        assert!(msg.open(&other, b"route").is_err());
        let original = B64.decode(msg.data).unwrap();
        for index in [
            0,
            WRAP,
            2 * WRAP,
            2 * WRAP + 24,
            original.len() - SIG,
            original.len() - 1,
        ] {
            let mut corrupted = original.clone();
            corrupted[index] ^= 1;
            let data = B64.encode(corrupted);
            assert!(
                Envelope { data: &data, ..msg }
                    .open(&bob, b"route")
                    .is_err()
            );
        }
    }
}
