//! Operator-authorized AUTH3 changes. The replacement store is staged using
//! Users::save_new; activation requires explicit restart or AccountReloadHandle.
use super::{Users,Role,Result,Error,hash_password,parse_hash,kdf,table_name,username,MAX_USERS,LOGIN_KEY_BYTES};
use super::User;
use argon2::PasswordVerifier;
use aws_lc_rs::digest::{Context,SHA256,digest};
use std::collections::BTreeSet;
use crate::pq_identity::{self,ACCOUNT_KEY_REQUEST_MAGIC};

/// New-key proof is scoped to one specific source AUTH3 store, operation,
/// database identity and account. It is not administrative authorization.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum AccountKeyChange { Add, Rotate, Recover }
impl AccountKeyChange {
    pub fn parse(s:&str)->Result<Self>{match s{
        "add"=>Ok(Self::Add),"rotate"=>Ok(Self::Rotate),"recover"=>Ok(Self::Recover),
        _=>Err(Error::Invalid("account key operation must be add, rotate, or recover")),
    }}
    fn tag(self)->u8{match self{Self::Add=>1,Self::Rotate=>2,Self::Recover=>3}}
}

fn hash_field(ctx:&mut Context,b:&[u8]){
    ctx.update(&(b.len() as u64).to_be_bytes());ctx.update(b);
}
impl Users {
    // Canonical fingerprint of the configuration, independent of file order
    // and any runtime table-ID resolution. Changing any credential/ACL/role
    // invalidates all pending enrollment requests from the old store.
    pub fn configuration_fingerprint(&self)->Result<[u8;32]> {
        self.validate_key_store(true)?;
        let id=self.db_identity.ok_or(Error::Invalid("strict AUTH3 store required"))?;
        let mut h=Context::new(&SHA256);
        h.update(b"ATOMDB-AUTH3-STATE-V1\0");h.update(&id);h.update(&(self.users.len() as u64).to_be_bytes());
        for (name,user) in &self.users{
            hash_field(&mut h,name.as_bytes());
            hash_field(&mut h,user.role.name().as_bytes());
            hash_field(&mut h,user.phc.as_bytes());
            h.update(&(user.tables.len() as u64).to_be_bytes());
            for t in &user.tables{hash_field(&mut h,t.as_bytes());}
            hash_field(&mut h,user.signing_key.as_ref().ok_or(Error::Invalid("missing AUTH3 public key"))?);
        }
        Ok(h.finish().as_ref().try_into().unwrap())
    }
    fn lifecycle_prefix(&self,change:AccountKeyChange,name:&str,new_public:&[u8])->Result<Vec<u8>> {
        let state=self.configuration_fingerprint()?;
        if !username(name)||new_public.len()!=LOGIN_KEY_BYTES||new_public.iter().all(|b|*b==0) {
            return Err(Error::Invalid("invalid lifecycle account or public key"));
        }
        if self.users.values().any(|u|u.signing_key.as_deref()==Some(new_public)){
            return Err(Error::Invalid("replacement public key is already enrolled"));
        }
        match change {
            AccountKeyChange::Add if self.users.contains_key(name)=>return Err(Error::Exists),
            AccountKeyChange::Add if self.users.len()>=MAX_USERS=>return Err(Error::Invalid("user count limit")),
            AccountKeyChange::Add=>(),
            _ if !self.users.contains_key(name)=>return Err(Error::NotFound),
            _=>(),
        }
        let mut b=Vec::with_capacity(pq_identity::ACCOUNT_KEY_REQUEST_MAX);
        b.extend_from_slice(ACCOUNT_KEY_REQUEST_MAGIC);b.push(change.tag());
        b.extend_from_slice(&self.db_identity.ok_or(Error::Invalid("strict AUTH3 store required"))?);
        b.extend_from_slice(&state);b.extend_from_slice(digest(&SHA256,new_public).as_ref());
        b.push(name.len() as u8);b.extend_from_slice(name.as_bytes());
        Ok(b)
    }
    /// Generate a public, bounded request for the new private-key owner.
    /// The request alone cannot change a server or authenticate an account.
    pub fn account_key_request(&self,change:AccountKeyChange,name:&str,new_public:&[u8])->Result<Vec<u8>> {
        let mut b=self.lifecycle_prefix(change,name,new_public)?;
        let mut nonce=[0u8;32];getrandom::getrandom(&mut nonce).map_err(|_|Error::Invalid("secure randomness unavailable"))?;
        b.extend_from_slice(&nonce);Ok(b)
    }
    fn authorize_new_key(&self,change:AccountKeyChange,name:&str,new_public:&[u8],request:&[u8],proof:&[u8])->Result<()> {
        let prefix=self.lifecycle_prefix(change,name,new_public)?;
        if request.len()!=prefix.len()+32||!request.starts_with(&prefix) {
            return Err(Error::Invalid("stale or mismatched account-key request"));
        }
        pq_identity::verify_account_key_request(new_public,request,proof)
    }
    /// Rotate ONLY the login key. Preserve the password verifier, role,
    /// identity and table ACL. Requires proof from the new key holder.
    pub fn rotate_account_key(&mut self,name:&str,new_public:&[u8],request:&[u8],proof:&[u8])->Result<()> {
        self.authorize_new_key(AccountKeyChange::Rotate,name,new_public,request,proof)?;
        self.users.get_mut(name).unwrap().signing_key=Some(new_public.to_vec());
        Ok(())
    }
    /// Trusted offline operator recovery when the old key/password is lost
    /// or compromised. Replace BOTH credentials, preserving role and ACL.
    /// Never accept the old key or old password as the replacement.
    pub fn recover_account_key(&mut self,name:&str,new_password:&[u8],new_public:&[u8],request:&[u8],proof:&[u8])->Result<()> {
        self.authorize_new_key(AccountKeyChange::Recover,name,new_public,request,proof)?;
        if !(12..=1024).contains(&new_password.len()) {return Err(Error::Invalid("new auth password length 12..1024 bytes"));}
        let user=self.users.get(name).unwrap();
        if kdf()?.verify_password(new_password,&parse_hash(&user.phc)?).is_ok(){
            return Err(Error::Invalid("recovery requires a different password"));
        }
        // No mutations until every fallible validation/hash has succeeded.
        let phc=hash_password(new_password)?;
        let user=self.users.get_mut(name).unwrap();user.phc=phc;user.signing_key=Some(new_public.to_vec());Ok(())
    }
    /// Add an account without possessing any existing account's password or
    /// private key. Real proof of possession is mandatory for the new key.
    /// `tables=None` is raw mode, Some is explicit relational mode.
    pub fn add_account_key(&mut self,name:&str,role:Role,password:&[u8],tables:Option<&[String]>,new_public:&[u8],request:&[u8],proof:&[u8])->Result<()> {
        self.authorize_new_key(AccountKeyChange::Add,name,new_public,request,proof)?;
        if role!=Role::Admin&&!self.users.values().any(|u|u.role==Role::Admin) {
            return Err(Error::Invalid("enroll an administrator first"));
        }
        let mut acl=BTreeSet::new();
        match tables{
            Some(tables)=>{
                if tables.len()>256||role==Role::Admin&&!tables.is_empty()||role!=Role::Admin&&tables.is_empty(){
                    return Err(Error::Invalid("non-admin table ACL required; admin accesses all tables"));
                }
                // Existing raw non-admin users have no ACL and retaining them
                // on a relational deployment would deny all their table access.
                if self.users.values().any(|u|u.role!=Role::Admin&&u.tables.is_empty()){
                    return Err(Error::Invalid("raw account store cannot add relational accounts"));
                }
                for t in tables{if !acl.insert(table_name(t)?){return Err(Error::Invalid("duplicate ACL table"));}}
            }
            None if self.users.values().any(|u|!u.tables.is_empty())=>return Err(Error::Invalid("relational account store requires explicit ACL")),
            None=>(),
        }
        let phc=hash_password(password)?;
        self.users.insert(name.into(),User{role,phc,tables:acl,ids:BTreeSet::new(),signing_key:Some(new_public.to_vec())});
        Ok(())
    }
    /// Stage a revocation after a trusted offline operator decision.
    /// Credentials cease working after explicit activation via the live
    /// reload barrier or complete stop/restart. Never remove the last admin.
    pub fn revoke_account_key(&mut self,name:&str)->Result<()> {
        self.configuration_fingerprint()?;
        let user=self.users.get(name).ok_or(Error::NotFound)?;
        if self.users.len()==1||user.role==Role::Admin&&self.users.values().filter(|u|u.role==Role::Admin).count()==1{
            return Err(Error::Invalid("cannot revoke the last administrator or account"));
        }
        self.users.remove(name);Ok(())
    }
}
