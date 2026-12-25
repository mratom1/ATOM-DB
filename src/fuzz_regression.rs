//! Seeded, bounded mutation campaigns. Test-only PRNG; not cryptographic.
use super::*;
pub(crate) struct Rng(pub u64);
impl Rng{
    pub(crate) fn next(&mut self)->u64{let mut x=self.0;x^=x<<13;x^=x>>7;x^=x<<17;self.0=x;x}
    pub(crate) fn range(&mut self,n:usize)->usize{(self.next()%n as u64)as usize}
    pub(crate) fn fill(&mut self,b:&mut [u8]){for x in b{*x=self.next()as u8;}}
}
pub(crate) fn mutate(rng:&mut Rng,mut b:Vec<u8>,variable:bool)->Vec<u8>{
    let edits=1+rng.range(16);
    for _ in 0..edits{
        if b.is_empty(){if variable{b.push(rng.next()as u8);}continue;}
        let j=rng.range(b.len());
        match rng.range(if variable{6}else{4}){
            0=>b[j]^=1u8<<rng.range(8),
            1=>b[j]=rng.next()as u8,
            2=>b[j]=0,
            3=>b[j]=255,
            4 if b.len()<4096=>b.insert(j,rng.next()as u8),
            5=>{b.remove(j);},
            _=>{}
        }
    }
    b
}

#[test]
fn seeded_native_header_page_mutation_fuzz(){
    let mut rng=Rng(0xaddb519f72460153);
    let m=Meta{version:VERSION,generation:7,ps:4096,root:50,pages:100,count:24};
    let seed=encode_header(m);
    let mut accepted_headers=0usize;
    let mut rejected_headers=0usize;
    for i in 0..100_000{
        let mut b=if i%31==0{
            let mut p=vec![0; rng.range(8192)];rng.fill(&mut p);p
        }else{mutate(&mut rng,seed.clone(),i%7==0)};
        if b.len()==HEADER_SLOT as usize&&i%2==0{
            let n=b.len()-4;let c=crc(&b[..n]);set32(&mut b,n,c);
        }
        match decode_header(&b){
            Ok(meta)=>{
                accepted_headers+=1;
                assert!(valid_page_size(meta.ps)&&meta.root<=meta.pages);
                assert!(end_offset(meta.pages,meta.ps).is_ok());
                assert_eq!(decode_header(&encode_header(meta)).unwrap(),meta);
            },
            Err(_)=>rejected_headers+=1,
        }
    }
    let mut accepted_pages=0usize;let mut rejected_pages=0usize;
    for i in 0..100_000{
        let ps=[4096,8192,16384,32768,65536][i%5];
        let page=match i%3{
            0=>Page::Leaf(vec![Entry{key:1,value:Value::Inline(b"abc".to_vec())},Entry{key:7,value:Value::Overflow{first:8,len:100}}]),
            1=>Page::Inner{first:2,slots:vec![(12,4),(22,6)]},
            _=>Page::Blob{next:2,data:vec![7;31]},
        };
        let mut b=if i%41==0{let mut v=vec![0;rng.range(8192)];rng.fill(&mut v);v}
            else{mutate(&mut rng,encode_page(&page,ps).unwrap(),i%11==0)};
        if b.len()==ps&&i%2==0{let c=crc(&b[4..]);set32(&mut b,0,c);}
        let id=if i%13==0{0}else{100};
        match decode_page(&b,id){
            Ok(decoded)=>{
                accepted_pages+=1;
                let canonical=encode_page(&decoded,b.len()).unwrap();
                assert!(decode_page(&canonical,id).is_ok());
            },
            Err(_)=>rejected_pages+=1,
        }
    }
    println!("native fuzz seed=addb519f72460153 header_cases=100000 accepted={accepted_headers} rejected={rejected_headers} page_cases=100000 accepted={accepted_pages} rejected={rejected_pages}");
    assert!(accepted_headers>0&&rejected_headers>0&&accepted_pages>0&&rejected_pages>0);
}

#[test]
fn seeded_anchor_and_actual_aead_journal_mutations(){
    let mut rng=Rng(0x1441aabd53ff7201);
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("anchor.atomdb");
    let mut db=Db::create_encrypted(&p,4096,b"fixture",None).unwrap();
    db.put(1,b"fixture").unwrap();let a=db.capture_rollback_anchor().unwrap();
    let mut anchor_ok=0;
    for i in 0..100_000{
        let b=mutate(&mut rng,a.to_bytes().to_vec(),i%2==0);
        if let Ok(x)=crate::rollback_anchor::RollbackAnchor::from_bytes(&b){
            anchor_ok+=1;
            assert_eq!(crate::rollback_anchor::RollbackAnchor::from_hex(&x.to_hex()).unwrap(),x);
        }
        let lossy=String::from_utf8_lossy(&b);
        let _=crate::rollback_anchor::RollbackAnchor::from_hex(&lossy);
    }
    let body=vec![0x42;128];
    let valid=db.file.seal_journal(&body).unwrap();
    assert_eq!(&*db.file.open_journal(&valid,body.len()).unwrap(),&body);
    let mut accepted=0;
    for i in 0..20_000{
        let mut mutated=valid.clone();
        if i%7==0{mutated.truncate(rng.range(valid.len()));}
        else if i%11==0{mutated.push(rng.next()as u8);}
        else {let j=rng.range(mutated.len());mutated[j]^=1u8<<rng.range(8);}
        if db.file.open_journal(&mutated,body.len()).is_ok(){accepted+=1;}
    }
    assert_eq!(accepted,0);
    println!("anchor fuzz seed=1441aabd53ff7201 binary+hex_cases=100000 format_accepted={anchor_ok}; actual_aead_mutations=20000 accepted=0");
}

#[test]
fn impossible_generation_zero_and_short_decoder_inputs_fail_closed(){
    let m=Meta{version:VERSION,generation:0,ps:4096,root:1,pages:1,count:1};
    assert!(decode_header(&encode_header(m)).is_err());
    let overflow=Meta{version:VERSION,generation:1,ps:65536,root:1,pages:u64::MAX,count:1};
    assert!(decode_header(&encode_header(overflow)).is_err());
    for n in 0..32{assert!(decode_header(&vec![0;n]).is_err());assert!(decode_page(&vec![0;n],1).is_err());}
}
