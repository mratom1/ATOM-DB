package main
import ("fmt";"log";"os";atomdb "github.com/mratom1/ATOM-DB/sdk/go")
func main(){
 if len(os.Args)!=2||os.Getenv("ATOMDB_DEMO_PASSWORD")==""{log.Fatal("usage: ATOMDB_DEMO_PASSWORD=... go run . NEW.atomdb")}
 db,e:=atomdb.Open(os.Args[1],atomdb.Options{Create:true,Password:[]byte(os.Getenv("ATOMDB_DEMO_PASSWORD"))});if e!=nil{log.Fatal(e)};defer db.Close()
 must:=func(e error){if e!=nil{log.Fatal(e)}}
 must(db.Execute("CREATE TABLE notes(id UNSIGNED PRIMARY KEY,note TEXT)",nil,nil))
 must(db.Execute("INSERT INTO notes VALUES(?,?)",[]any{uint64(1),"မြန်မာ"},nil))
 must(db.Execute("UPDATE notes SET note=? WHERE id=?",[]any{"ATOM DB မြန်မာ",uint64(1)},nil))
 must(db.ReadOnly("SELECT note FROM notes WHERE id=?",[]any{uint64(1)},func(e atomdb.Event)error{if e.Kind==2{fmt.Println(e.Values)};return nil}))
}
