import com.atomdb.AtomDatabase;
import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
public class Quickstart {
 public static void main(String[] args) {
  if(args.length!=1||System.getenv("ATOMDB_DEMO_PASSWORD")==null)throw new IllegalArgumentException("Set ATOMDB_DEMO_PASSWORD and NEW.atomdb");
  byte[] pw=System.getenv("ATOMDB_DEMO_PASSWORD").getBytes(StandardCharsets.UTF_8);
  try(AtomDatabase db=AtomDatabase.open(args[0],true,true,true,0,pw,null)){
   db.sql("CREATE TABLE notes(id UNSIGNED PRIMARY KEY,note TEXT)",null,null);
   db.sql("INSERT INTO notes VALUES (?,?)",new AtomDatabase.Value[]{AtomDatabase.Value.unsigned(BigInteger.ONE),AtomDatabase.Value.text("မြန်မာ")},null);
   db.sql("SELECT note FROM notes",null,e->{if(e.kind==AtomDatabase.ROW)System.out.println(e.values[0].asText());return true;});
  } finally {java.util.Arrays.fill(pw,(byte)0);}
 }
}
