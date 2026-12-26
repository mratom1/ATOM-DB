import { Database } from "@atomdb/embedded";
const password=process.env.ATOMDB_DEMO_PASSWORD;
if (!password || !process.argv[2]) throw new Error("Set demo password and NEW.atomdb");
const db=new Database(process.argv[2],{create:true,password:Buffer.from(password)});
try { db.execute("CREATE TABLE notes(id UNSIGNED PRIMARY KEY,note TEXT)");
  db.execute("INSERT INTO notes VALUES(?,?)", [1n,"မြန်မာ"]);
  console.log(db.query("SELECT id,note FROM notes WHERE id=?",[1n]));
} finally { db.close(); }
