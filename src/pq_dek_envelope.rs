//! Detached, opt-in ML-KEM-768 owner recovery envelope for an existing ATOMENC2
//! random DEK. It deliberately does NOT grant a read-only account or make
//! legacy password opens require PQ keys. Retain an independent rollback
//! anchor and protect the recipient private key as a full database credential.
use crate::{Error,Result,valid_page_size};
use crate::encrypted_file::random;
use aws_lc_rs::{kem::{Ciphertext,DecapsulationKey,EncapsulationKey,ML_KEM_768},
    digest::{digest,SHA256},hkdf,constant_time};
use chacha20poly1305::{XChaCha20Poly1305,KeyInit,XNonce,Tag,aead::AeadInPlace};
use zeroize::Zeroizing;

const MAGIC:&[u8;8]=b"ATPQDEK1";
const DOMAIN:&[u8]=b"ATOM DB ML-KEM-768 detached owner DEK envelope v1\0";
pub const PUBLIC_KEY_BYTES:usize=1184;
pub const PRIVATE_KEY_BYTES:usize=2400;
pub const CIPHERTEXT_BYTES:usize=1088;
const CT_BYTES:usize=CIPHERTEXT_BYTES;
const HEADER:usize=128+CT_BYTES;
pub const ENVELOPE_BYTES:usize=HEADER+32+16;

fn auth()->Error{Error::Corrupt("PQ owner envelope authentication failed")}

/// Independently generated owner keypair. No Debug, no implicit secret export.
/// This is a high-privilege owner credential, NOT a remote account key.
pub struct OwnerKemKey{
    private:DecapsulationKey,
    public:[u8;PUBLIC_KEY_BYTES],
}
impl OwnerKemKey{
    pub fn generate()->Result<Self>{
        let private=DecapsulationKey::generate(&ML_KEM_768).map_err(|_|auth())?;
        let ek=private.encapsulation_key().map_err(|_|auth())?;
        let public=ek.key_bytes().map_err(|_|auth())?.as_ref().try_into().map_err(|_|auth())?;
        Ok(Self{private,public})
    }
    /// Import a pair after proving possession with a fresh encapsulation.
    /// The caller must securely erase the original private byte buffer.
    pub fn from_raw(private_bytes:&[u8],public_bytes:&[u8])->Result<Self>{
        if private_bytes.len()!=PRIVATE_KEY_BYTES||public_bytes.len()!=PUBLIC_KEY_BYTES{
            return Err(auth());
        }
        let private=DecapsulationKey::new(&ML_KEM_768,private_bytes).map_err(|_|auth())?;
        let ek=EncapsulationKey::new(&ML_KEM_768,public_bytes).map_err(|_|auth())?;
        let (ct,ss)=ek.encapsulate().map_err(|_|auth())?;
        let recovered=private.decapsulate(Ciphertext::from(ct.as_ref())).map_err(|_|auth())?;
        constant_time::verify_slices_are_equal(ss.as_ref(),recovered.as_ref()).map_err(|_|auth())?;
        let public=public_bytes.try_into().map_err(|_|auth())?;
        Ok(Self{private,public})
    }
    pub fn public_key(&self)->&[u8;PUBLIC_KEY_BYTES]{&self.public}
    /// Explicit owner backup. Private bytes must not be logged or stored
    /// alongside their encrypted database/envelope on an untrusted server.
    pub fn backup_private_key(&self)->Result<Zeroizing<Vec<u8>>>{
        let key=self.private.key_bytes().map_err(|_|auth())?;
        Ok(Zeroizing::new(key.as_ref().to_vec()))
    }
}

#[derive(Clone,Copy,PartialEq,Eq)]
pub(crate) struct Binding{
    pub mode:u32,pub page_size:u32,pub identity:[u8;16],pub credential_generation:u64,
}
/// Pluggable owner decapsulation boundary. A hardware-backed implementation
/// may keep its private key outside the database process. The returned
/// session secret is sensitive and zeroized; this trait is not a claim that
/// a particular HSM/KMS or TEE has been tested.
pub trait OwnerDecapsulator{
    fn recipient_public_key(&self)->&[u8;PUBLIC_KEY_BYTES];
    fn decapsulate(&self,ciphertext:&[u8;CIPHERTEXT_BYTES])->Result<Zeroizing<[u8;32]>>;
}
impl OwnerDecapsulator for OwnerKemKey{
    fn recipient_public_key(&self)->&[u8;PUBLIC_KEY_BYTES]{self.public_key()}
    fn decapsulate(&self,ciphertext:&[u8;CIPHERTEXT_BYTES])->Result<Zeroizing<[u8;32]>>{
        let secret=self.private.decapsulate(Ciphertext::from(ciphertext.as_slice())).map_err(|_|auth())?;
        Ok(Zeroizing::new(secret.as_ref().try_into().map_err(|_|auth())?))
    }
}
/// Syntax only, not authenticated until unseal + slot seal verification.
pub(crate) fn inspect_binding(envelope:&[u8])->Result<Binding>{
    if envelope.len()!=ENVELOPE_BYTES||&envelope[..8]!=MAGIC{return Err(auth());}
    let b=Binding{
        mode:u32::from_le_bytes(envelope[8..12].try_into().map_err(|_|auth())?),
        page_size:u32::from_le_bytes(envelope[12..16].try_into().map_err(|_|auth())?),
        identity:envelope[16..32].try_into().map_err(|_|auth())?,
        credential_generation:u64::from_le_bytes(envelope[32..40].try_into().map_err(|_|auth())?),
    };
    if !matches!(b.mode,1|2|7)||!valid_page_size(b.page_size){return Err(auth());}
    Ok(b)
}
fn derive(secret:&[u8],header:&[u8])->Result<Zeroizing<[u8;32]>>{
    let salt=hkdf::Salt::new(hkdf::HKDF_SHA256,&header[72..104]);
    let prk=salt.extract(secret);
    let info=[DOMAIN,header];
    let mut key=Zeroizing::new([0;32]);
    prk.expand(&info,hkdf::HKDF_SHA256).map_err(|_|auth())?.fill(&mut *key).map_err(|_|auth())?;
    Ok(key)
}
pub(crate) fn seal(dek:&[u8;32],binding:Binding,recipient:&[u8])->Result<[u8;ENVELOPE_BYTES]>{
    if !matches!(binding.mode,1|2|7)||!valid_page_size(binding.page_size)||recipient.len()!=PUBLIC_KEY_BYTES{
        return Err(Error::Invalid("unsupported PQ owner envelope binding"));
    }
    let ek=EncapsulationKey::new(&ML_KEM_768,recipient).map_err(|_|auth())?;
    let (ct,secret)=ek.encapsulate().map_err(|_|auth())?;
    let mut b=[0;ENVELOPE_BYTES];
    b[..8].copy_from_slice(MAGIC);
    b[8..12].copy_from_slice(&binding.mode.to_le_bytes());
    b[12..16].copy_from_slice(&binding.page_size.to_le_bytes());
    b[16..32].copy_from_slice(&binding.identity);
    b[32..40].copy_from_slice(&binding.credential_generation.to_le_bytes());
    b[40..72].copy_from_slice(digest(&SHA256,recipient).as_ref());
    random(&mut b[72..128])?;
    if ct.as_ref().len()!=CT_BYTES{return Err(auth());}
    b[128..HEADER].copy_from_slice(ct.as_ref());
    let key=derive(secret.as_ref(),&b[..HEADER])?;
    let cipher=XChaCha20Poly1305::new_from_slice(&*key).map_err(|_|auth())?;
    let mut wrapped=Zeroizing::new(*dek);
    let tag=cipher.encrypt_in_place_detached(XNonce::from_slice(&b[104..128]),&b[..HEADER],&mut *wrapped).map_err(|_|auth())?;
    b[HEADER..HEADER+32].copy_from_slice(&*wrapped);
    b[HEADER+32..].copy_from_slice(&tag);
    Ok(b)
}
pub(crate) fn unseal(envelope:&[u8],owner:&dyn OwnerDecapsulator)->Result<(Binding,Zeroizing<[u8;32]>)>{
    let b=inspect_binding(envelope)?;
    if envelope[40..72]!=*digest(&SHA256,owner.recipient_public_key()).as_ref(){return Err(auth());}
    let ct:&[u8;CIPHERTEXT_BYTES]=envelope[128..HEADER].try_into().map_err(|_|auth())?;
    let secret=owner.decapsulate(ct).map_err(|_|auth())?;
    let key=derive(&*secret,&envelope[..HEADER])?;
    let cipher=XChaCha20Poly1305::new_from_slice(&*key).map_err(|_|auth())?;
    let mut dek=Zeroizing::new(<[u8;32]>::try_from(&envelope[HEADER..HEADER+32]).map_err(|_|auth())?);
    cipher.decrypt_in_place_detached(XNonce::from_slice(&envelope[104..128]),&envelope[..HEADER],&mut *dek,
        Tag::from_slice(&envelope[HEADER+32..])).map_err(|_|auth())?;
    Ok((b,dek))
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn fresh_dek_same_identity_and_generation_rejects_old_envelope(){
        let owner=OwnerKemKey::generate().unwrap();
        let identity=[11;16];
        let (first,meta,state)=crate::rotatable_envelope::new_envelope_identity(1,4096,identity,3,b"old",None).unwrap();
        let (fresh,_,new_state)=crate::rotatable_envelope::new_envelope_identity(1,4096,identity,3,b"new",None).unwrap();
        assert_ne!(&*state.dek,&*new_state.dek);
        let binding=Binding{mode:meta.mode,page_size:meta.ps,identity:meta.identity,credential_generation:meta.generation};
        let e=seal(&state.dek,binding,owner.public_key()).unwrap();
        let (b,old)=unseal(&e,&owner).unwrap();
        assert!(crate::rotatable_envelope::open_with_owner_dek(&fresh,b,old).is_err());
        let (b,old)=unseal(&e,&owner).unwrap();
        assert!(crate::rotatable_envelope::open_with_owner_dek(&first,b,old).is_ok());
    }
}
