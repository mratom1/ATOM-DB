package org.mratom.atomdbqa.runtime61116092;

import android.app.Activity;
import android.os.Bundle;
import android.os.Build;
import android.util.Log;
import android.widget.TextView;
import com.atomdb.AtomDatabase;
import com.atomdb.AtomDatabase.Value;
import java.io.File;
import java.io.FileInputStream;
import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.Arrays;
import java.util.UUID;

/**
 * Disposable, app-private real JNI runtime smoke. No network permissions,
 * no access to user data, and no existing database is overwritten.
 */
public final class MainActivity extends Activity {
    public static final String TAG = "ATOMDB_ANDROID_QA";
    private static final BigInteger MAX = BigInteger.ONE.shiftLeft(64).subtract(BigInteger.ONE);
    private static final String WORD = "မြန်မာစာ 😀 စမ်းသပ်မှု";
    private static final String UPDATED = "ပြင်ဆင်ပြီး ✅";
    private static final byte[] BLOB = {0, (byte)255, 42};
    private static final byte[] PASSWORD = "synthetic-qa-only-password".getBytes(StandardCharsets.UTF_8);
    private static final byte[] KEY = new byte[32];
    static { Arrays.fill(KEY, (byte)0x42); }

    private static native int[] nativeCapabilities();

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        final TextView view = new TextView(this);
        view.setTextSize(20); view.setText("ATOM DB native runtime QA running...");
        setContentView(view);
        final String supplied = getIntent().getStringExtra("run_id");
        final String run = supplied != null && supplied.matches("[A-Za-z0-9_-]{1,64}")
                ? supplied : "local_" + System.currentTimeMillis();
        new Thread(() -> {
            try {
                String result = smoke(run);
                Log.i(TAG, "PASS run=" + run + " " + result);
                runOnUiThread(() -> view.setText("PASS\n" + result));
            } catch (Throwable e) {
                Log.e(TAG, "FAIL run=" + run + " " + e.getClass().getName() + ": " + e.getMessage(), e);
                runOnUiThread(() -> view.setText("FAIL\n" + e.getClass().getName() + ": " + e.getMessage()));
            }
        }, "atomdb-disposable-qa").start();
    }

    private static void require(boolean ok, String reason) {
        if (!ok) throw new AssertionError(reason);
    }

    private static void sql(AtomDatabase db, String statement, Value... parameters) {
        require(db.sql(statement, parameters, event -> true), "SQL unexpectedly cancelled");
    }

    private static byte[] hash(File f) throws Exception {
        MessageDigest sha = MessageDigest.getInstance("SHA-256");
        try (FileInputStream stream = new FileInputStream(f)) {
            byte[] bytes = new byte[65536];
            int n;
            while ((n = stream.read(bytes)) != -1) sha.update(bytes, 0, n);
        }
        return sha.digest();
    }

    private static void exactRow(AtomDatabase db, String expected) {
        int[] rows = {0};
        require(db.sql("SELECT id,v,p FROM qa_words WHERE id=?", new Value[]{Value.unsigned(MAX)}, event -> {
            if (event.kind == AtomDatabase.ROW) {
                rows[0]++;
                require(event.values.length == 3, "unexpected field count");
                require(event.values[0].asUnsigned().equals(MAX), "u64 maximum changed");
                require(event.values[1].asText().equals(expected), "Myanmar/emoji changed");
                require(event.values[2].tag == AtomDatabase.BLOB &&
                        Arrays.equals(event.values[2].bytes, BLOB), "blob changed");
            }
            return true;
        }), "SELECT cancelled");
        require(rows[0] == 1, "exactly one native row expected");
        AtomDatabase.Counts counts = db.check();
        require(counts.tables.equals(BigInteger.ONE) && counts.records.equals(BigInteger.ONE),
                "integrity counts not exact");
    }

    private static void rejectCredentials(File path, byte[] password, byte[] key) throws Exception {
        byte[] before = hash(path);
        boolean rejected = false;
        try (AtomDatabase ignored = AtomDatabase.open(path.getAbsolutePath(),
                false, true, true, 0, password, key)) {
            // Any opened handle for an incorrect credential is a real failure.
        } catch (AtomDatabase.AtomDbException expected) {
            rejected = true;
        }
        require(rejected, "incorrect credentials unexpectedly opened encrypted database");
        require(Arrays.equals(before, hash(path)), "credential failure modified database");
    }

    private String smoke(String run) throws Exception {
        // Android may recreate the Activity while an earlier worker is still
        // starting. Allocate each attempt its own directory atomically; do not
        // race on the external run ID or delete a previous attempt's files.
        File fixtureDir = new File(getFilesDir(), "atomdb-qa-" + run + "-" + UUID.randomUUID());
        require(fixtureDir.mkdir(), "could not allocate exclusive QA directory");
        File path = new File(fixtureDir, "relational.atomdb");
        require(!path.exists(), "fixture name already exists; refusing overwrite");
        System.loadLibrary("atomdb");
        System.loadLibrary("atomdb_qa_caps");
        int[] caps = nativeCapabilities();
        require(caps != null && caps.length == 3 && caps[0] == 1, "native ABI mismatch");
        require(caps[1] == 0, "offline build must not advertise remote capability");
        // Android is Unix in this source freeze, so managed capability may be 1.
        // Java JNI SDK has no managed methods; merely observe capability here,
        // never claim to have verified Android managed cutover.
        require(caps[2] == 0 || caps[2] == 1, "invalid managed capability value");

        try (AtomDatabase db = AtomDatabase.open(path.getAbsolutePath(),
                true, true, true, 4096, PASSWORD, KEY)) {
            sql(db, "CREATE TABLE qa_words(id UNSIGNED PRIMARY KEY, v TEXT NOT NULL, p BLOB NOT NULL)");
            sql(db, "INSERT INTO qa_words VALUES(?,?,?)",
                    Value.unsigned(MAX), Value.text(WORD), Value.blob(BLOB));
            exactRow(db, WORD);
            sql(db, "UPDATE qa_words SET v=? WHERE id=?", Value.text(UPDATED), Value.unsigned(MAX));
            // Confirm ordinary delete plus explicit rolled-back savepoint never leaks a row.
            sql(db, "INSERT INTO qa_words VALUES(1,'second',X'00')");
            sql(db, "DELETE FROM qa_words WHERE id=1");
            sql(db, "BEGIN; SAVEPOINT qa; INSERT INTO qa_words VALUES(2,'discard',X'00'); ROLLBACK TO qa; COMMIT;");
            exactRow(db, UPDATED);
        }
        require(path.isFile() && path.length() > 0, "native encrypted file missing");
        byte[] wrongKey = KEY.clone(); wrongKey[0] ^= 1;
        rejectCredentials(path, "incorrect-fixture-password".getBytes(StandardCharsets.UTF_8), KEY);
        rejectCredentials(path, PASSWORD, wrongKey);
        try (AtomDatabase db = AtomDatabase.open(path.getAbsolutePath(),
                false, true, true, 0, PASSWORD, KEY)) {
            exactRow(db, UPDATED);
        }

        // Independent raw JNI CRUD and full unsigned key range.
        File raw = new File(fixtureDir, "raw.atomdb");
        require(!raw.exists(), "raw fixture name already exists; refusing overwrite");
        try (AtomDatabase db = AtomDatabase.open(raw.getAbsolutePath(),
                true, false, true, 4096, PASSWORD, KEY)) {
            db.put(MAX, WORD.getBytes(StandardCharsets.UTF_8));
            require(Arrays.equals(db.get(MAX), WORD.getBytes(StandardCharsets.UTF_8)), "raw native mismatch");
            require(db.check().records.equals(BigInteger.ONE), "raw integrity count mismatch");
        }
        try (AtomDatabase db = AtomDatabase.open(raw.getAbsolutePath(),
                false, false, true, 0, PASSWORD, KEY)) {
            require(Arrays.equals(db.get(MAX), WORD.getBytes(StandardCharsets.UTF_8)), "raw reopen mismatch");
            require(db.delete(MAX), "raw delete failed");
            require(db.get(MAX) == null && db.check().records.equals(BigInteger.ZERO), "raw delete integrity failed");
        }

        require(AtomDatabase.pqOwnerCapability()==3,"mandatory PQ owner capability missing");
        require(AtomDatabase.pqCompressionCapability()==1,"adaptive PQ compression capability missing");
        File pq=new File(fixtureDir,"pq.atomdb");String pqPath=pq.getAbsolutePath();
        try(AtomDatabase.PqOwner owner=AtomDatabase.generatePqOwner();AtomDatabase.PqOwner second=AtomDatabase.generatePqOwner()){
            byte[] anchor,next;
            try(AtomDatabase db=AtomDatabase.createPqOnlyCompressed(pqPath,owner.publicKey)){
                sql(db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT)");
                BigInteger g=db.nativeGeneration();
                StringBuilder repeated=new StringBuilder();for(int i=0;i<400;i++)repeated.append(WORD);
                require(db.sqlAtomicBatch("INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)",new Value[]{Value.unsigned(BigInteger.ONE),Value.text(repeated.toString()),Value.unsigned(BigInteger.valueOf(2)),Value.text(UPDATED)},null),"atomic batch");
                require(db.nativeGeneration().equals(g.add(BigInteger.ONE)),"atomic generation");
                boolean failed=false;
                try{db.sqlAtomicBatch("INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)",new Value[]{Value.unsigned(BigInteger.valueOf(3)),Value.text(WORD),Value.unsigned(BigInteger.ONE),Value.text(UPDATED)},null);}catch(AtomDatabase.AtomDbException e){failed=true;}
                require(failed&&db.nativeGeneration().equals(g.add(BigInteger.ONE)),"batch partial commit");
                anchor=db.captureRollbackAnchor();
            }
            rejectCredentials(pq,PASSWORD,KEY);
            try(AtomDatabase db=AtomDatabase.openPqOnly(pqPath,true,owner,anchor)){
                StringBuilder exact=new StringBuilder();for(int i=0;i<400;i++)exact.append(WORD);
                final String expectedCompressed=exact.toString();final int[] compressedRows={0};
                require(db.sql("SELECT v FROM t WHERE id=1",null,event->{if(event.kind==AtomDatabase.ROW){require(event.values.length==1&&expectedCompressed.equals(event.values[0].asText()),"compressed Unicode row exact");compressedRows[0]++;}return true;}),"adaptive read cancelled");
                require(compressedRows[0]==1,"adaptive compressed row count");
                require(db.rotatePqOwner(second.publicKey).equals(BigInteger.ONE),"PQ owner generation");next=db.captureRollbackAnchor();
            }
            boolean oldDenied=false;
            try(AtomDatabase ignored=AtomDatabase.openPqOnly(pqPath,true,owner,next)){ignored.check();}catch(AtomDatabase.AtomDbException e){oldDenied=true;}
            require(oldDenied,"old PQ owner accepted");
            try(AtomDatabase db=AtomDatabase.openPqOnly(pqPath,true,second,next)){
                require(db.check().records.equals(BigInteger.valueOf(2)),"PQ reopen exact");
                File fresh=new File(fixtureDir,"pq-fresh.atomdb");byte[] oldHash=db.captureRollbackAnchor();
                byte[] freshAnchor=db.freshPqCopy(fresh.getAbsolutePath(),owner);
                require(Arrays.equals(oldHash,db.captureRollbackAnchor()),"fresh copy modified source");
                try(AtomDatabase copied=AtomDatabase.openPqOnly(fresh.getAbsolutePath(),true,owner,freshAnchor)){
                    require(copied.check().records.equals(BigInteger.valueOf(2)),"fresh PQ copy exact");
                }
            }
        }

        return "abi=" + Build.SUPPORTED_ABIS[0] + " api=" + Build.VERSION.SDK_INT +
                " native_abi=" + caps[0] + " remote_cap=" + caps[1] + " managed_cap_observed=" + caps[2] +
                " encrypted_relational_CRUD/reopen/wrong_password/wrong_key/u64_max/Myanmar/blob/savepoint=exact" +
                " encrypted_raw_CRUD/reopen/u64_max=exact; PQ-only/atomic/owner-rotation/adaptive-compression=exact; Android managed runtime not exercised";
    }
}
