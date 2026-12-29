//! Optional version-2 wrapped data key envelope. Rewrapping credentials never
//! rewrites data pages; it does NOT rotate the data-encryption key.
use crate::{Error,Result,valid_page_size};
use crate::encrypted_file::{cipher_for,random};
use chacha20poly1305::{XChaCha20Poly1305,KeyInit,XNonce,Tag,aead::AeadInPlace};
use zeroize::Zeroizing;

pub(crate) const MAGIC2:&[u8;8]=b"ATOMENC2";
pub(crate) const SLOT_SIZE:usize=2048;
const SEAL_TAG:usize=SLOT_SIZE-16;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct CredentialStatus{
    pub generation:u64,
    /// Both independently authenticated slots use current credential generation.
    pub redundant:bool,
}
pub(crate) struct RotationState{
    pub(crate) dek:Zeroizing<[u8;32]>,
    pub(crate) status:CredentialStatus,
    pub(crate) active:u8,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) struct SlotMeta{
    pub mode:u32,pub ps:u32,pub identity:[u8;16],pub generation:u64,pub key_file:bool,
}
fn auth()->Error{Error::Corrupt("rotatable encrypted envelope authentication failed")}
fn parse(slot:&[u8],index:u8)->Result<SlotMeta>{
    if slot.len()!=SLOT_SIZE||&slot[..8]!=MAGIC2||!matches!(slot[8],1|2)||
        slot[9]>1||slot[10]!=index||slot[11]!=0||slot[152..SEAL_TAG].iter().any(|&x|x!=0){
        return Err(Error::Corrupt("invalid rotatable credential slot"));
    }
    let ps=u32::from_le_bytes(slot[12..16].try_into().unwrap());
    if !valid_page_size(ps){return Err(Error::Corrupt("rotatable envelope page size"));}
    Ok(SlotMeta{mode:slot[8]as u32,ps,identity:slot[16..32].try_into().unwrap(),
        generation:u64::from_le_bytes(slot[32..40].try_into().unwrap()),key_file:slot[9]!=0})
}
fn dek_cipher(dek:&[u8;32])->Result<XChaCha20Poly1305>{XChaCha20Poly1305::new_from_slice(dek).map_err(|_|auth())}
fn unwrap(slot:&[u8],meta:SlotMeta,password:&[u8],key:Option<&[u8;32]>)->Result<Zeroizing<[u8;32]>>{
    if meta.key_file!=key.is_some(){return Err(auth());}
    let kek=cipher_for(password,key,&slot[40..56])?;
    let mut dek=Zeroizing::new(<[u8;32]>::try_from(&slot[80..112]).unwrap());
    kek.decrypt_in_place_detached(XNonce::from_slice(&slot[56..80]),&slot[..80],&mut *dek,Tag::from_slice(&slot[112..128])).map_err(|_|auth())?;
    verify_seal(slot,&*dek)?;
    Ok(dek)
}
fn verify_seal(slot:&[u8],dek:&[u8;32])->Result<()>{
    let cipher=dek_cipher(dek)?;
    cipher.decrypt_in_place_detached(XNonce::from_slice(&slot[128..152]),&slot[..SEAL_TAG],&mut [],Tag::from_slice(&slot[SEAL_TAG..])).map_err(|_|auth())?;
    Ok(())
}
pub(crate) fn build_slot(index:u8,meta:SlotMeta,dek:&[u8;32],password:&[u8],key:Option<&[u8;32]>)->Result<[u8;SLOT_SIZE]>{
    if index>1||!matches!(meta.mode,1|2)||!valid_page_size(meta.ps)||meta.key_file!=key.is_some(){return Err(Error::Invalid("invalid rotatable slot configuration"));}
    let mut b=[0;SLOT_SIZE];
    b[..8].copy_from_slice(MAGIC2);b[8]=meta.mode as u8;b[9]=u8::from(key.is_some());b[10]=index;
    b[12..16].copy_from_slice(&meta.ps.to_le_bytes());b[16..32].copy_from_slice(&meta.identity);b[32..40].copy_from_slice(&meta.generation.to_le_bytes());
    random(&mut b[40..80])?;random(&mut b[128..152])?;
    let kek=cipher_for(password,key,&b[40..56])?;
    let mut wrapped=Zeroizing::new(*dek);
    let tag=kek.encrypt_in_place_detached(XNonce::from_slice(&b[56..80]),&b[..80],&mut *wrapped).map_err(|_|auth())?;
    b[80..112].copy_from_slice(&*wrapped);b[112..128].copy_from_slice(&tag);
    let cipher=dek_cipher(dek)?;
    let seal=cipher.encrypt_in_place_detached(XNonce::from_slice(&b[128..152]),&b[..SEAL_TAG],&mut []).map_err(|_|auth())?;
    b[SEAL_TAG..].copy_from_slice(&seal);
    Ok(b)
}
pub(crate) fn new_envelope(mode:u32,ps:u32,password:&[u8],key:Option<&[u8;32]>)->Result<([u8;4096],SlotMeta,RotationState)>{
    let mut identity=[0;16];random(&mut identity)?;
    new_envelope_identity(mode,ps,identity,0,password,key)
}
/// Internal-only fresh DEK generation preserving managed database identity.
pub(crate) fn new_envelope_identity(mode:u32,ps:u32,identity:[u8;16],generation:u64,password:&[u8],key:Option<&[u8;32]>)->Result<([u8;4096],SlotMeta,RotationState)>{
    let mut dek=Zeroizing::new([0;32]);random(&mut *dek)?;
    let meta=SlotMeta{mode,ps,identity,generation,key_file:key.is_some()};
    let mut envelope=[0u8;4096];
    envelope[..SLOT_SIZE].copy_from_slice(&build_slot(0,meta,&*dek,password,key)?);
    envelope[SLOT_SIZE..].copy_from_slice(&build_slot(1,meta,&*dek,password,key)?);
    Ok((envelope,meta,RotationState{dek,status:CredentialStatus{generation,redundant:true},active:1}))
}
fn verify_metadata(a:SlotMeta,b:SlotMeta)->Result<()>{
    if a.mode!=b.mode||a.ps!=b.ps||a.identity!=b.identity||
        a.generation.abs_diff(b.generation)>1{
        return Err(Error::Corrupt("rotatable credential slots disagree"));
    }
    Ok(())
}
pub(crate) fn open_envelope(envelope:&[u8;4096],password:&[u8],key:Option<&[u8;32]>)->Result<(SlotMeta,RotationState)>{
    let slots=[&envelope[..SLOT_SIZE],&envelope[SLOT_SIZE..]];
    let metas=[parse(slots[0],0)?,parse(slots[1],1)?];
    verify_metadata(metas[0],metas[1])?;
    // Independently try both supplied credentials; same DEK authenticates
    // both slot metadata, including generation of one not unwrap-able by
    // an older password. Do not trust unverified public generation numbers.
    let mut keys=[unwrap(slots[0],metas[0],password,key).ok(),unwrap(slots[1],metas[1],password,key).ok()];
    let a=if metas[0].generation>metas[1].generation{0}else{1};
    let candidate=keys[0].as_ref().or(keys[1].as_ref()).ok_or_else(auth)?;
    verify_seal(slots[0],candidate)?;
    verify_seal(slots[1],candidate)?;
    let redundant=metas[0].generation==metas[1].generation;
    if redundant&&(keys[0].is_none()||keys[1].is_none()){return Err(auth());}
    for other in keys.iter().flatten(){if &**other!=&**candidate{return Err(auth());}}
    let dek=keys[a].take().ok_or_else(auth)?;
    Ok((metas[a],RotationState{dek,status:CredentialStatus{generation:metas[a].generation,redundant},active:a as u8}))
}
/// Explicit independent slot authentication for non-destructive salvage;
/// no automatic fallback, caller must specify credential generation/slot.
pub(crate) fn open_selected_slot(envelope:&[u8;4096],index:u8,password:&[u8],key:Option<&[u8;32]>)->Result<(SlotMeta,RotationState)>{
    if index>1{return Err(Error::Invalid("credential slot must be 0 or 1"));}
    let slot=&envelope[index as usize*SLOT_SIZE..(index as usize+1)*SLOT_SIZE];
    let meta=parse(slot,index)?;
    let dek=unwrap(slot,meta,password,key)?;
    Ok((meta,RotationState{dek,status:CredentialStatus{generation:meta.generation,redundant:false},active:index}))
}

/// Authenticate both slots with the separately sealed owner DEK; no fallback
/// to a single damaged slot or an older credential generation.
#[cfg(feature="pq-identity")]
pub(crate) fn open_with_owner_dek(envelope:&[u8;4096],binding:crate::pq_dek_envelope::Binding,
    dek:Zeroizing<[u8;32]>)->Result<(SlotMeta,RotationState)>{
    let slots=[&envelope[..SLOT_SIZE],&envelope[SLOT_SIZE..]];
    let metas=[parse(slots[0],0)?,parse(slots[1],1)?];
    verify_metadata(metas[0],metas[1])?;
    verify_seal(slots[0],&dek)?;verify_seal(slots[1],&dek)?;
    let a=if metas[0].generation>metas[1].generation{0}else{1};
    let meta=metas[a];
    if meta.mode!=binding.mode||meta.ps!=binding.page_size||meta.identity!=binding.identity||
        meta.generation!=binding.credential_generation||metas[0].generation!=metas[1].generation{
        return Err(auth());
    }
    Ok((meta,RotationState{dek,status:CredentialStatus{generation:meta.generation,redundant:true},active:a as u8}))
}
