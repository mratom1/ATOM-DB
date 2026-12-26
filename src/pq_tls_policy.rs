//! Opt-in strict post-quantum PKI policy. Rustls/WebPKI/AWS-LC still perform
//! all cryptographic verification, path building, hostname and time checks.
//! The narrow DER checks below only add a stricter algorithm/profile gate.
use crate::{Error,Result};
use rustls::{
    CertificateError, DigitallySignedStruct, RootCertStore, SignatureScheme,
    client::{WebPkiServerVerifier,danger::{HandshakeSignatureValid,ServerCertVerified,ServerCertVerifier}},
    crypto::{CryptoProvider,WebPkiSupportedAlgorithms},
    sign::{CertifiedKey,SingleCertAndKey},
    pki_types::{CertificateDer,PrivateKeyDer,ServerName,UnixTime,alg_id::ML_DSA_65},
    server::ParsedCertificate,
};
use std::sync::Arc;

pub const PROFILE:&str="TLS 1.3 / X25519MLKEM768 / AES-256-GCM / ML-DSA-65 certificate chain and handshake";
const MAX_CERT_BYTES:usize=64*1024;
const MAX_CHAIN:usize=16;
const KEY_BYTES:usize=1952;
const SIG_BYTES:usize=3309;
const SCHEME:SignatureScheme=SignatureScheme::ML_DSA_65;

/// Select only ML-DSA-65 for both X.509 path signatures and TLS
/// CertificateVerify. No leaked allocations, global configuration, or fallback.
pub(crate) fn provider()->Result<Arc<CryptoProvider>>{
    let mut p=(*crate::server::tls_crypto_provider()).clone();
    let mapping=p.signature_verification_algorithms.mapping;
    let position=mapping.iter().position(|(scheme,_)|*scheme==SCHEME)
        .ok_or(Error::Invalid("ML-DSA-65 TLS signature support unavailable"))?;
    let all=mapping[position].1;
    if all.len()!=1||
        all[0].public_key_alg_id().as_ref()!=ML_DSA_65.as_ref()||
        all[0].signature_alg_id().as_ref()!=ML_DSA_65.as_ref(){
        return Err(Error::Invalid("unexpected ML-DSA-65 signature provider"));
    }
    p.signature_verification_algorithms=WebPkiSupportedAlgorithms{
        all,mapping:&mapping[position..position+1],
    };
    Ok(Arc::new(p))
}

fn invalid_cert()->rustls::Error{
    rustls::Error::InvalidCertificate(CertificateError::BadEncoding)
}
fn denied_cert()->rustls::Error{
    rustls::Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure)
}

/// Read only fixed, known ASN.1 DER TLV envelope fields. Enforce canonical
/// definite lengths and checked slicing; no certificate-body parser or custom
/// cryptographic validation. WebPKI independently validates the full syntax.
fn field<'a>(input:&mut &'a [u8],tag:u8)->core::result::Result<&'a [u8],rustls::Error>{
    let (&actual,rest)=input.split_first().ok_or_else(invalid_cert)?;
    if actual!=tag{return Err(invalid_cert());}
    let (&first,rest)=rest.split_first().ok_or_else(invalid_cert)?;
    let (len,rest)=if first<0x80{(usize::from(first),rest)}else{
        let n=usize::from(first&0x7f);
        if n==0||n>3||rest.len()<n||rest[0]==0{return Err(invalid_cert());}
        let mut len=0usize;
        for b in &rest[..n]{len=len.checked_mul(256).and_then(|v|v.checked_add(usize::from(*b))).ok_or_else(invalid_cert)?;}
        if len<128{return Err(invalid_cert());}
        (len,&rest[n..])
    };
    if len>rest.len(){return Err(invalid_cert());}
    let (value,tail)=rest.split_at(len);
    *input=tail;
    Ok(value)
}

fn sequence(input:&[u8])->core::result::Result<&[u8],rustls::Error>{
    let mut cursor=input;
    let value=field(&mut cursor,0x30)?;
    if !cursor.is_empty(){return Err(invalid_cert());}
    Ok(value)
}

/// Require the ML-DSA-65 algorithm identifier with absent parameters on both
/// the certificate signature and the subject public key. The pinned trust
/// anchor is itself independently supplied by the application; its
/// self-signature is not a replacement for independently establishing trust.
fn check_certificate(cert:&CertificateDer<'_>)->core::result::Result<(),rustls::Error>{
    if cert.as_ref().len()>MAX_CERT_BYTES{return Err(denied_cert());}
    // Full WebPKI DER parse also confirms inner and outer signatureAlgorithm agree.
    let parsed=ParsedCertificate::try_from(cert)?;
    let mut outer=sequence(cert.as_ref())?;
    let _tbs=field(&mut outer,0x30)?;
    if field(&mut outer,0x30)?!=ML_DSA_65.as_ref(){return Err(denied_cert());}
    let sig=field(&mut outer,0x03)?;
    if sig.len()!=SIG_BYTES+1||sig[0]!=0||!outer.is_empty(){return Err(denied_cert());}
    let spki=parsed.subject_public_key_info();
    let mut key=sequence(spki.as_ref())?;
    if field(&mut key,0x30)?!=ML_DSA_65.as_ref(){return Err(denied_cert());}
    let raw=field(&mut key,0x03)?;
    if raw.len()!=KEY_BYTES+1||raw[0]!=0||!key.is_empty(){return Err(denied_cert());}
    Ok(())
}

fn map_error(e:impl std::fmt::Display)->Error{
    Error::Io(std::io::Error::other(e.to_string()))
}

/// Strictly check each configured trust anchor instead of relying on
/// WebPKI to reject a classical root only when it is encountered on a path.
pub(crate) fn roots_add(roots:&mut RootCertStore,cert:CertificateDer<'_>)->Result<()>{
    check_certificate(&cert).map_err(map_error)?;
    roots.add(cert).map_err(map_error)
}

pub(crate) fn server_key(
    certs:Vec<CertificateDer<'static>>,
    key:PrivateKeyDer<'static>,
    provider:&CryptoProvider,
)->Result<Arc<SingleCertAndKey>>{
    if certs.is_empty()||certs.len()>MAX_CHAIN{return Err(Error::Invalid("strict PQ TLS certificate chain size"));}
    for cert in &certs{check_certificate(cert).map_err(map_error)?;}
    let certified=CertifiedKey::from_der(certs,key,provider).map_err(map_error)?;
    // Do not use from_der's best-effort unknown-key-consistency behavior.
    certified.keys_match().map_err(map_error)?;
    if certified.key.choose_scheme(&[SCHEME]).is_none_or(|signer|signer.scheme()!=SCHEME){
        return Err(Error::Invalid("strict PQ TLS requires an ML-DSA-65 signing key"));
    }
    Ok(Arc::new(SingleCertAndKey::from(certified)))
}

/// Adds policy checks atop—not instead of—standard WebPKI verification.
/// Check all presented certificates including unused extras, not just the
/// selected path. WebPKI verifies all path signatures with provider.all
/// restricted to ML-DSA-65, including the issuer public key algorithm.
#[derive(Debug)]
pub(crate) struct StrictVerifier(Arc<WebPkiServerVerifier>);
impl StrictVerifier{
    pub(crate) fn new(roots:RootCertStore,p:Arc<CryptoProvider>)->Result<Arc<Self>>{
        let webpki=WebPkiServerVerifier::builder_with_provider(Arc::new(roots),p)
            .build().map_err(map_error)?;
        Ok(Arc::new(Self(webpki)))
    }
}
impl ServerCertVerifier for StrictVerifier{
    fn verify_server_cert(
        &self,end:&CertificateDer<'_>,chain:&[CertificateDer<'_>],name:&ServerName<'_>,
        ocsp:&[u8],now:UnixTime,
    )->core::result::Result<ServerCertVerified,rustls::Error>{
        if chain.len()>=MAX_CHAIN{return Err(denied_cert());}
        check_certificate(end)?;
        for cert in chain{check_certificate(cert)?;}
        self.0.verify_server_cert(end,chain,name,ocsp,now)
    }
    fn verify_tls12_signature(
        &self,_:&[u8],_:&CertificateDer<'_>,_:&DigitallySignedStruct,
    )->core::result::Result<HandshakeSignatureValid,rustls::Error>{
        Err(denied_cert())
    }
    fn verify_tls13_signature(
        &self,message:&[u8],cert:&CertificateDer<'_>,dss:&DigitallySignedStruct,
    )->core::result::Result<HandshakeSignatureValid,rustls::Error>{
        if dss.scheme!=SCHEME{return Err(denied_cert());}
        self.0.verify_tls13_signature(message,cert,dss)
    }
    fn supported_verify_schemes(&self)->Vec<SignatureScheme>{vec![SCHEME]}
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn rejects_noncanonical_or_truncated_der_envelope(){
        for bytes in [&[][..],&[0x30,0x80,0,0],&[0x30,0x81,0x00],&[0x30,0x82,0,0x80],
            &[0x30,0x84,1,1,1,1],&[0x30,0x03,0x30],&[0x30,0,0xff],&[0x02,0]]{
            assert!(sequence(bytes).is_err());
        }
        assert_eq!(sequence(&[0x30,0]).unwrap(),&[]);
        let provider=provider().unwrap();
        assert_eq!(provider.signature_verification_algorithms.supported_schemes(),vec![SCHEME]);
        assert_eq!(provider.signature_verification_algorithms.all.len(),1);
    }
}
