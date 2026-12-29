//! ATOMENC3: opt-in mandatory ML-KEM-768 owner access. Page/frame format
//! remains unchanged; only the authenticated 4 KiB envelope differs.
//! Password-only ATOMENC1/2 APIs must never accept this header.
use crate::{Error,Result,valid_page_size,encrypted_file::random,
    pq_dek_envelope::{self as pq,Binding,OwnerDecapsulator,ENVELOPE_BYTES},
    rotatable_envelope::{SlotMeta,RotationState,CredentialStatus,SLOT_SIZE}};
use chacha20poly1305::{XChaCha20Poly1305,KeyInit,XNonce,Tag,aead::AeadInPlace};
use zeroize::Zeroizing;
pub(crate) const MAGIC:&[u8;8]=b"ATOMENC3";
const INNER_START:usize=16;
const INNER_END:usize=INNER_START+ENVELOPE_BYTES;
const NONCE_END:usize=INNER_END+24;
const SEAL_END:usize=SLOT_SIZE-16;
fn auth()->Error{Error::Corrupt("mandatory PQ credential envelope authentication failed")}
fn cipher(dek:&[u8;32])->Result<XChaCha20Poly1305>{XChaCha20Poly1305::new_from_slice(dek).map_err(|_|auth())}
fn parse(slot:&[u8],index:u8)->Result<Binding>{
    if slot.len()!=SLOT_SIZE||&slot[..8]!=MAGIC||slot[8]!=index||
        slot[9..16].iter().any(|&x|x!=0)||slot[NONCE_END..SEAL_END].iter().any(|&x|x!=0){return Err(auth());}
    pq::inspect_binding(&slot[INNER_START..INNER_END])
}
fn verify(slot:&[u8],dek:&[u8;32])->Result<()>{
    cipher(dek)?.decrypt_in_place_detached(XNonce::from_slice(&slot[INNER_END..NONCE_END]),
        &slot[..SEAL_END],&mut [],Tag::from_slice(&slot[SEAL_END..])).map_err(|_|auth())
}
pub(crate) fn build_slot(index:u8,binding:Binding,dek:&[u8;32],recipient:&[u8])->Result<[u8;SLOT_SIZE]>{
    if index>1{return Err(auth());}
    let mut slot=[0;SLOT_SIZE];slot[..8].copy_from_slice(MAGIC);slot[8]=index;
    slot[INNER_START..INNER_END].copy_from_slice(&pq::seal(dek,binding,recipient)?);
    random(&mut slot[INNER_END..NONCE_END])?;
    let tag=cipher(dek)?.encrypt_in_place_detached(XNonce::from_slice(&slot[INNER_END..NONCE_END]),&slot[..SEAL_END],&mut []).map_err(|_|auth())?;
    slot[SEAL_END..].copy_from_slice(&tag);
    Ok(slot)
}
fn meta(b:Binding)->SlotMeta{SlotMeta{mode:b.mode,ps:b.page_size,identity:b.identity,generation:b.credential_generation,key_file:false}}
pub(crate) fn create(mode:u32,ps:u32,recipient:&[u8])->Result<([u8;4096],SlotMeta,RotationState)>{
    if !matches!(mode,1|2|7)||!valid_page_size(ps){return Err(Error::Invalid("invalid PQ-only DB mode/page size"));}
    let mut dek=Zeroizing::new([0;32]);random(&mut *dek)?;
    let mut identity=[0;16];random(&mut identity)?;
    let b=Binding{mode,page_size:ps,identity,credential_generation:0};
    let a=build_slot(0,b,&dek,recipient)?;let c=build_slot(1,b,&dek,recipient)?;
    let mut envelope=[0;4096];envelope[..SLOT_SIZE].copy_from_slice(&a);
    envelope[SLOT_SIZE..].copy_from_slice(&c);
    Ok((envelope,meta(b),RotationState{dek,status:CredentialStatus{generation:0,redundant:true},active:1}))
}
pub(crate) fn open(envelope:&[u8;4096],owner:&dyn OwnerDecapsulator)->Result<(SlotMeta,RotationState)>{
    let slots=[&envelope[..SLOT_SIZE],&envelope[SLOT_SIZE..]];
    let b=[parse(slots[0],0)?,parse(slots[1],1)?];
    if b[0].mode!=b[1].mode||b[0].page_size!=b[1].page_size||b[0].identity!=b[1].identity||
        b[0].credential_generation.abs_diff(b[1].credential_generation)>1{return Err(auth());}
    let mut keys=[pq::unseal(&slots[0][INNER_START..INNER_END],owner).ok().map(|(_,k)|k),
                  pq::unseal(&slots[1][INNER_START..INNER_END],owner).ok().map(|(_,k)|k)];
    let a=if b[0].credential_generation>b[1].credential_generation{0}else{1};
    let candidate=keys[0].as_ref().or(keys[1].as_ref()).ok_or_else(auth)?;
    verify(slots[0],candidate)?;verify(slots[1],candidate)?;
    let redundant=b[0].credential_generation==b[1].credential_generation;
    if redundant&&(keys[0].is_none()||keys[1].is_none()){return Err(auth());}
    for k in keys.iter().flatten(){
        aws_lc_rs::constant_time::verify_slices_are_equal(&**k,&**candidate).map_err(|_|auth())?;
    }
    // A correct old owner cannot open the newest credential generation.
    let dek=keys[a].take().ok_or_else(auth)?;
    Ok((meta(b[a]),RotationState{dek,status:CredentialStatus{generation:b[a].credential_generation,redundant},active:a as u8}))
}
