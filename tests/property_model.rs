use atomdb::{Db,relational::{RelDb,Row,Value},sql};
use std::collections::BTreeMap;

struct Rng(u64);
impl Rng{
    fn n(&mut self)->u64{let mut x=self.0;x^=x<<13;x^=x>>7;x^=x<<17;self.0=x;x}
    fn pick(&mut self,n:u64)->u64{self.n()%n}
    fn key(&mut self)->u64{if self.pick(17)==0{u64::MAX}else{self.pick(200)}}
    fn value(&mut self)->Vec<u8>{
        let len=if self.pick(30)==0{8192+self.pick(4096)}else{self.pick(1024)};
        (0..len).map(|_|self.n()as u8).collect()
    }
}
fn raw_check(db:&mut Db,model:&BTreeMap<u64,Vec<u8>>){
    assert_eq!(db.check().unwrap(),model.len()as u64);
    let mut cursor=db.cursor().unwrap();
    for(k,v)in model{assert_eq!(cursor.next().unwrap().unwrap(),(*k,v.clone()));}
    assert!(cursor.next().is_none());
}

#[test]
fn seeded_raw_crud_commit_rollback_reopen_matches_btreemap(){
    let d=tempfile::tempdir().unwrap();
    let mut ops=0usize;let mut commits=0usize;let mut rollbacks=0usize;let mut reopens=0usize;
    for (i,seed) in [0x1234_abcd_8877_6655,0xdeaf_baad_0001_0002,0x7192_8283_4556_7788,0x9021_aaff_9342_1155,0x8877_6655_4433_2211,0xabc9_51de_3217_09ba,0xfaaa_3331_2229_0001,0x8181_9292_eaea_fafa].into_iter().enumerate(){
        let mut rng=Rng(seed);let p=d.path().join(format!("raw-{i}.atomdb"));let encrypted=i%2==1;let ps=[4096,8192,16384,32768][i%4];
        let open=||if encrypted{Db::open_encrypted(&p,b"fixture",None).unwrap()}else{Db::open(&p).unwrap()};
        let mut db=if encrypted{Db::create_encrypted(&p,ps,b"fixture",None).unwrap()}else{Db::create(&p,ps).unwrap()};
        db.configure_buffers(ps as usize*4,ps as usize*2).unwrap();
        let mut model=BTreeMap::new();
        for round in 0..100{
            let mut candidate=model.clone();let mut tx=db.transaction().unwrap();
            for _ in 0..10{
                let k=rng.key();ops+=1;
                match rng.pick(4){
                    0|1=>{let v=rng.value();tx.put(k,&v).unwrap();candidate.insert(k,v);}
                    2=>{let expected=candidate.remove(&k).is_some();assert_eq!(tx.delete(k).unwrap(),expected);}
                    _=>assert_eq!(tx.get(k).unwrap().as_ref(),candidate.get(&k)),
                }
            }
            if rng.pick(4)==0{tx.rollback();rollbacks+=1;}else{tx.commit().unwrap();model=candidate;commits+=1;}
            if round%10==0{raw_check(&mut db,&model);}
            if round%25==24{drop(db);db=open();raw_check(&mut db,&model);reopens+=1;db.configure_buffers(ps as usize*4,ps as usize*2).unwrap();}
        }
        raw_check(&mut db,&model);
    }
    println!("raw property seeds=8 transaction_attempts=800 ops={ops} committed={commits} rolled_back={rollbacks} reopens={reopens}");
    assert_eq!(ops,8000);
}

fn row(id:u64,n:i64,group:Option<i64>,word:Option<&str>)->Row{
    Row{id,values:vec![Value::Integer(n),group.map(Value::Integer).unwrap_or(Value::Null),word.map(|s|Value::Text(s.into())).unwrap_or(Value::Null)]}
}
fn relational_check(db:&mut RelDb,model:&BTreeMap<u64,Row>,rng:&mut Rng){
    assert_eq!(db.check().unwrap(),(1,model.len()as u64));
    let mut seen=vec![];
    db.scan("terms",0,u64::MAX,|r|{seen.push(r);Ok(true)}).unwrap();
    assert_eq!(seen,model.values().cloned().collect::<Vec<_>>());
    for group in 0..4{
        let mut actual=vec![];
        db.scan_posting_range("terms","group_id",&Value::Integer(group),&Value::Integer(group),|r|{actual.push(r);Ok(true)}).unwrap();
        assert_eq!(actual,model.values().filter(|r|r.values[1]==Value::Integer(group)).cloned().collect::<Vec<_>>());
    }
    for text in ["မြန်မာ","hello","é","e\u{301}","😀"]{
        let mut actual=vec![];
        db.scan_text_eq("terms","word",&Value::Text(text.into()),|r|{actual.push(r);Ok(true)}).unwrap();
        assert_eq!(actual,model.values().filter(|r|r.values[2]==Value::Text(text.into())).cloned().collect::<Vec<_>>());
    }
    if !model.is_empty(){
        let expected=model.values().nth(rng.pick(model.len()as u64)as usize).unwrap().clone();
        assert_eq!(db.lookup_unique("terms","number",&expected.values[0]).unwrap(),Some(expected));
    }
}
#[test]
fn seeded_relational_index_crud_and_atomic_unique_failure_property(){
    let d=tempfile::tempdir().unwrap();let mut ops=0usize;let mut commits=0;let mut rollbacks=0;let mut reopens=0;
    for (i,seed) in [0xf811_dd34_bb11_78a1,0xa010_9bf1_dfac_2843,0x3391_abde_1920_dfea,0x74b0_06b3_fff9_cd12].into_iter().enumerate(){
        let mut rng=Rng(seed);let p=d.path().join(format!("rel-{i}.atomdb"));let enc=i%2==1;
        let open=||if enc{RelDb::open_encrypted(&p,b"fixture",None).unwrap()}else{RelDb::open(&p).unwrap()};
        let mut db=if enc{RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap()}else{RelDb::create(&p,4096).unwrap()};
        sql::execute_script(&mut db,"CREATE TABLE terms (id UNSIGNED PRIMARY KEY, number INTEGER NOT NULL, group_id INTEGER, word TEXT); CREATE UNIQUE INDEX ix_n ON terms(number); CREATE INDEX ix_g ON terms(group_id); CREATE INDEX ix_w ON terms(word);",|_|Ok(())).unwrap();
        let mut model:BTreeMap<u64,Row>=BTreeMap::new();
        for round in 0..100{
            let mut candidate=model.clone();let mut tx=db.transaction().unwrap();
            for _ in 0..4{
                let id=rng.pick(80);
                ops+=1;
                if rng.pick(4)==0{
                    let expected=candidate.remove(&id).is_some();assert_eq!(tx.delete("terms",id).unwrap(),expected);
                }else{
                    // Stable distinct numeric unique key per row with random sign.
                    let n=id as i64*2+(rng.pick(2)as i64);
                    let g=if rng.pick(5)==0{None}else{Some(rng.pick(4)as i64)};
                    let text=[Some("မြန်မာ"),Some("hello"),Some("é"),Some("e\u{301}"),Some("😀"),None][rng.pick(6)as usize];
                    let value=row(id,n,g,text);
                    if candidate.contains_key(&id){tx.update("terms",value.clone()).unwrap();}
                    else{tx.insert("terms",value.clone()).unwrap();}
                    candidate.insert(id,value);
                }
            }
            if rng.pick(4)==0{tx.rollback();rollbacks+=1;}else{tx.commit().unwrap();model=candidate;commits+=1;}
            if round%10==0{relational_check(&mut db,&model,&mut rng);}
            if round%25==24{drop(db);db=open();relational_check(&mut db,&model,&mut rng);reopens+=1;}
            if round%20==19&&model.len()>=2{
                let mut it=model.values();let first=it.next().unwrap().clone();let mut second=it.next().unwrap().clone();
                second.values[0]=first.values[0].clone();
                let mut tx=db.transaction().unwrap();assert!(tx.update("terms",second).is_err());assert!(tx.commit().is_err());
                relational_check(&mut db,&model,&mut rng);
            }
        }
        relational_check(&mut db,&model,&mut rng);
    }
    println!("relational property seeds=4 transactions=400 ops={ops} committed={commits} rolled_back={rollbacks} reopens={reopens} unique_conflict_rounds<=20");
    assert_eq!(ops,1600);
}
