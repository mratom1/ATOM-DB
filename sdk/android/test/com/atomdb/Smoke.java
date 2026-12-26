package com.atomdb;
import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.nio.file.Files;
import java.nio.file.Path;
import static com.atomdb.AtomDatabase.*;
public final class Smoke {
    static void expect(boolean condition,String reason){if(!condition)throw new AssertionError(reason);}
    static byte[] bytes(String s){return s.getBytes(StandardCharsets.UTF_8);}
    public static void main(String[] args)throws Exception{
        if(args.length!=1)throw new IllegalArgumentException("new temp directory path");
        Path dir=Path.of(args[0]);Files.createDirectories(dir);
        String raw=dir.resolve("raw.atomdb").toString(), rel=dir.resolve("rel.atomdb").toString();
        byte[] password=bytes("fixture only"), key=new byte[32];Arrays.fill(key,(byte)7);
        BigInteger max=BigInteger.ONE.shiftLeft(64).subtract(BigInteger.ONE);
        String text="မြန်မာ supplementary 😀; DELETE FROM words";
        try{
            try(AtomDatabase db=AtomDatabase.open(raw,true,false,true,0,password,key)){
                db.put(max,bytes(text));db.put(BigInteger.ZERO,new byte[0]);
                expect(Arrays.equals(db.get(max),bytes(text)),"raw exact UTF8");expect(db.get(BigInteger.ONE)==null,"missing raw");
                List<BigInteger> seen=new ArrayList<>();
                expect(db.scan(BigInteger.ZERO,max,(k,v)->{seen.add(unsignedBits(k));return true;}),"completed scan");
                expect(seen.equals(List.of(BigInteger.ZERO,max)),"full u64 ordering");
                expect(!db.scan(BigInteger.ZERO,max,(k,v)->false),"cancel scan");
                expect(db.check().records.equals(BigInteger.TWO),"raw check");
            }
            boolean wrong=false;
            try(AtomDatabase ignored=AtomDatabase.open(raw,false,false,true,0,bytes("wrong"),key)){ignored.check();}
            catch(AtomDbException e){wrong=true;}
            expect(wrong,"wrong credential rejected");
            try(AtomDatabase db=AtomDatabase.open(raw,false,false,true,0,password,key)){
                expect(db.delete(max)&&!db.delete(max),"raw delete");
            }
            try(AtomDatabase db=AtomDatabase.open(rel,true,true,true,0,password,key)){
                expect(db.sql("CREATE TABLE words (id UNSIGNED PRIMARY KEY, word TEXT, n INTEGER, b BOOLEAN, raw BLOB, r REAL, nil TEXT)",null,null),"schema");
                Value[] params={Value.unsigned(max),Value.text(text),Value.integer(-4),Value.bool(true),Value.blob(new byte[]{0,(byte)255,7}),Value.real(3.25),Value.nil()};
                expect(db.sql("INSERT INTO words VALUES (?, ?, ?, ?, ?, ?, ?)",params,null),"insert");
                List<Event> events=new ArrayList<>();
                expect(db.sql("SELECT * FROM words WHERE id=?",new Value[]{Value.unsigned(max)},e->{events.add(e);return true;}),"select");
                Value[] row=events.stream().filter(e->e.kind==ROW).findFirst().orElseThrow().values;
                expect(row[0].asUnsigned().equals(max)&&row[1].asText().equals(text)&&row[2].bits==-4&&row[3].bits==1&&row[4].bytes[1]==(byte)255&&row[5].real==3.25&&row[6].tag==NULL,"exact typed values");
                expect(events.get(events.size()-1).kind==TRANSACTION&&events.get(events.size()-1).values[0].asText().equals("commit"),"commit notification");
                expect(!db.sql("DELETE FROM words WHERE id=?",new Value[]{Value.unsigned(max)},e->e.kind!=AFFECTED),"cancelled mutation");
                expect(db.check().records.equals(BigInteger.ONE),"cancellation rollback");
                boolean callbackFailed=false;
                try{db.sql("DELETE FROM words WHERE id=?",new Value[]{Value.unsigned(max)},e->{if(e.kind==AFFECTED)throw new IllegalArgumentException("fixture callback");return true;});}
                catch(IllegalArgumentException x){callbackFailed=true;}
                expect(callbackFailed&&db.check().records.equals(BigInteger.ONE),"callback exception rolls back");
                boolean finalFailed=false;
                try{db.sql("UPDATE words SET n=-5 WHERE id=?",new Value[]{Value.unsigned(max)},e->{if(e.kind==TRANSACTION)throw new IllegalArgumentException("fixture final event");return true;});}
                catch(IllegalStateException x){finalFailed=true;}
                expect(finalFailed,"final callback failure distinguished");
                List<Event> updated=new ArrayList<>();
                expect(db.sql("SELECT n FROM words WHERE id=?",new Value[]{Value.unsigned(max)},e->{updated.add(e);return true;}),"committed update readable");
                expect(updated.stream().filter(e->e.kind==ROW).findFirst().orElseThrow().values[0].bits==-5,"final callback cannot undo committed mutation");
                final boolean[] blocked={false};
                expect(db.sql("SELECT * FROM words",null,e->{try{db.check();}catch(IllegalStateException x){blocked[0]=true;}return true;}),"callback query");
                expect(blocked[0],"reentry blocked");
                expect(db.sql("ALTER TABLE words ADD COLUMN uid UUID",null,null),"uuid column");
                byte[] uuid={0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,(byte)255};
                expect(db.sql("UPDATE words SET uid=? WHERE id=?",new Value[]{Value.uuid(uuid),Value.unsigned(max)},null),"uuid bind");
                List<Event> uuids=new ArrayList<>();
                expect(db.sql("SELECT uid FROM words",null,e->{uuids.add(e);return true;}),"uuid select");
                expect(Arrays.equals(uuids.stream().filter(e->e.kind==ROW).findFirst().orElseThrow().values[0].asUuid(),uuid),"UUID bytes");
                expect(db.sql("ALTER TABLE words ADD COLUMN money DECIMAL",null,null),"decimal column");
                java.math.BigDecimal money=new java.math.BigDecimal("12345678901234567890.123456789");
                expect(db.sql("UPDATE words SET money=? WHERE id=?",new Value[]{Value.decimal(money),Value.unsigned(max)},null),"decimal bind");
                List<Event> decimals=new ArrayList<>();
                expect(db.sql("SELECT money FROM words",null,e->{decimals.add(e);return true;}),"decimal select");
                expect(decimals.stream().filter(e->e.kind==ROW).findFirst().orElseThrow().values[0].asDecimal().compareTo(money)==0,"decimal exact");
                expect(db.sql("ALTER TABLE words ADD COLUMN day DATE; ALTER TABLE words ADD COLUMN clock TIME; ALTER TABLE words ADD COLUMN stamp TIMESTAMP",null,null),"temporal columns");
                expect(db.sql("UPDATE words SET day=?,clock=?,stamp=? WHERE id=?",new Value[]{Value.dateDays(-1),Value.timeMicros(86399999999L),Value.timestampMicros(-1),Value.unsigned(max)},null),"temporal bind");
                List<Event> temporal=new ArrayList<>();expect(db.sql("SELECT day,clock,stamp FROM words",null,e->{temporal.add(e);return true;}),"temporal select");
                Value[] tv=temporal.stream().filter(e->e.kind==ROW).findFirst().orElseThrow().values;
                expect(tv[0].asDateDays()==-1&&tv[1].asTimeMicros()==86399999999L&&tv[2].asTimestampMicros()==-1,"signed temporal exact");
                String rawJson="{\"မြန်မာ\":\"စာ\",\"n\":123456789012345678901234567890.0}";
                expect(db.sql("ALTER TABLE words ADD COLUMN doc JSON",null,null),"JSON column");
                expect(db.sql("UPDATE words SET doc=? WHERE id=?",new Value[]{Value.json(rawJson),Value.unsigned(max)},null),"JSON bind");
                List<Event> docs=new ArrayList<>();
                expect(db.sql("SELECT doc FROM words",null,e->{docs.add(e);return true;}),"JSON select");
                expect(docs.stream().filter(e->e.kind==ROW).findFirst().orElseThrow().values[0].asJson().equals(rawJson),"exact JSON");




            }
            try(AtomDatabase db=AtomDatabase.open(rel,false,true,true,0,password,key)){
                expect(db.check().records.equals(BigInteger.ONE),"reopened relational");
            }
            System.out.println("JNI smoke passed");
        } finally {Arrays.fill(password,(byte)0);Arrays.fill(key,(byte)0);}
    }
}
