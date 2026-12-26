use atomdb::{relational::{RelDb,Value},sql};
fn main()->atomdb::Result<()>{
    let path=std::env::args().nth(1).ok_or(atomdb::Error::Invalid("usage: NEW.atomdb"))?;
    let password=std::env::var("ATOMDB_DEMO_PASSWORD").map_err(|_|atomdb::Error::Invalid("set demo password"))?;
    if password.is_empty(){return Err(atomdb::Error::Invalid("password required"));}
    let mut db=RelDb::create_encrypted(path,4096,password.as_bytes(),None)?;
    sql::execute_script(&mut db,"CREATE TABLE notes(id UNSIGNED PRIMARY KEY,note TEXT)",|_|Ok(()))?;
    sql::execute_prepared(&mut db,"INSERT INTO notes VALUES(?,?)",&[Value::Unsigned(1),Value::Text("မြန်မာ".into())],|_|Ok(()))?;
    println!("{:?}",db.get("notes",1)?);assert_eq!(db.check()?,(1,1));Ok(())
}
