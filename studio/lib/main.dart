import 'dart:async';
import 'package:flutter/services.dart';
import 'package:flutter/material.dart';
import 'package:file_selector/file_selector.dart';
import 'engine.dart';

void main() => runApp(const AtomStudio());

class AtomStudio extends StatelessWidget {
  const AtomStudio({super.key, this.nativeLibraryPath});
  final String? nativeLibraryPath;
  @override
  Widget build(BuildContext context) => MaterialApp(
    debugShowCheckedModeBanner: false,
    title: 'ATOM DB Studio',
    theme: ThemeData(
      useMaterial3: true,
      colorScheme: ColorScheme.fromSeed(seedColor: const Color(0xff1269b0)),
      fontFamily: null,
    ),
    darkTheme: ThemeData(
      useMaterial3: true,
      colorScheme: ColorScheme.fromSeed(
        seedColor: const Color(0xff50c8f4),
        brightness: Brightness.dark,
      ),
    ),
    themeMode: ThemeMode.system,
    home: StudioHome(nativeLibraryPath: nativeLibraryPath),
  );
}

typedef RowData = List<Map<String, Object?>>;

class Grid {
  Grid(Map<String, Object?> v)
    : columns = List<String>.from(v['columns'] as List? ?? const []),
      rows =
          (v['rows'] as List? ?? const [])
              .map(
                (r) =>
                    (r as List)
                        .map((c) => Map<String, Object?>.from(c as Map))
                        .toList(),
              )
              .toList(),
      affected = (v['affected'] ?? '0').toString();
  Grid.empty() : columns = [], rows = [], affected = '0';
  final List<String> columns;
  final List<RowData> rows;
  final String affected;
}

String showCell(Map<String, Object?> c) =>
    c['type'] == 'NULL' ? 'NULL' : (c['value'] ?? '').toString();
String ident(String s) {
  if (!RegExp(r'^[A-Za-z_][A-Za-z0-9_]{0,62}$').hasMatch(s))
    throw const FormatException(
      'Use letters, digits and underscore; start with a letter/underscore',
    );
  return s.toLowerCase();
}

Map<String, Object?> param(String type, String value) => {
  'type': type,
  'value': value,
};
const types = [
  'INTEGER',
  'UNSIGNED',
  'REAL',
  'BOOLEAN',
  'TEXT',
  'BLOB',
  'UUID',
  'DECIMAL',
  'DATE',
  'TIME',
  'TIMESTAMP',
  'JSON',
];

class Col {
  Col(
    this.name,
    this.type,
    this.nullable,
    this.primary,
    this.hasDefault,
    this.auto,
  );
  factory Col.from(RowData r) => Col(
    showCell(r[0]),
    showCell(r[1]),
    showCell(r[2]) == 'true',
    showCell(r[3]) == 'true',
    showCell(r[4]) == 'true',
    showCell(r[6]) == 'true',
  );
  final String name, type;
  final bool nullable, primary, hasDefault, auto;
}

class StudioHome extends StatefulWidget {
  const StudioHome({super.key, this.nativeLibraryPath});
  final String? nativeLibraryPath;
  @override
  State<StudioHome> createState() => _StudioHomeState();
}

class _StudioHomeState extends State<StudioHome> with WidgetsBindingObserver {
  EngineClient? engine;
  String? path, selected;
  bool busy = false,
      myanmar = false,
      encrypted = true,
      locked = false,
      lockPending = false;
  Timer? idle;
  bool get canWrite => path != null && encrypted && !locked && !busy;
  int tab = 0, tableOffset = 0;
  final pageSize = 100, tableBatch = 100;
  final sqlText = TextEditingController(
    text: 'SELECT * FROM messages ORDER BY id LIMIT 100;',
  );
  final List<String> history = [];
  final List<String?> previous = [];
  String? cursor;
  bool hasNext = false, hasMoreTables = false;
  Grid tables = Grid.empty(),
      data = Grid.empty(),
      schema = Grid.empty(),
      indexes = Grid.empty(),
      checks = Grid.empty(),
      foreign = Grid.empty(),
      status = Grid.empty(),
      sqlResult = Grid.empty();
  List<Col> get columns => schema.rows.map(Col.from).toList();
  String tr(String en, String mm) => myanmar ? mm : en;
  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    HardwareKeyboard.instance.addHandler(_key);
  }

  bool _key(KeyEvent e) {
    if (e is KeyDownEvent) touch();
    return false;
  }

  void touch() {
    idle?.cancel();
    if (path != null && encrypted && !locked)
      idle = Timer(const Duration(minutes: 5), () {
        if (busy) {
          lockPending = true;
        } else {
          lockDatabase();
        }
      });
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.paused &&
        encrypted &&
        !locked &&
        path != null) {
      if (busy) {
        lockPending = true;
      } else {
        lockDatabase();
      }
    }
  }

  @override
  void dispose() {
    idle?.cancel();
    HardwareKeyboard.instance.removeHandler(_key);
    WidgetsBinding.instance.removeObserver(this);
    sqlText.dispose();
    engine?.dispose();
    super.dispose();
  }

  void _clearData() {
    selected = null;
    tables = Grid.empty();
    data = Grid.empty();
    schema = Grid.empty();
    indexes = Grid.empty();
    checks = Grid.empty();
    foreign = Grid.empty();
    status = Grid.empty();
    sqlResult = Grid.empty();
    sqlText.clear();
    history.clear();
    previous.clear();
    cursor = null;
    tab = 0;
  }

  Future<void> lockDatabase() async {
    if (path == null || !encrypted || locked) return;
    if (busy) {
      lockPending = true;
      return;
    }
    idle?.cancel();
    await work(() async {
      await engine!.call('lock');
      locked = true;
      _clearData();
    });
  }

  Future<bool> verifyOwner({bool unlocking = false}) async {
    if (!encrypted || path == null) return false;
    final pw = TextEditingController(), key = TextEditingController();
    final agreed = await showDialog<bool>(
      context: context,
      builder:
          (c) => AlertDialog(
            title: Text(
              unlocking
                  ? tr('Unlock database', 'Database ပြန်ဖွင့်ရန်')
                  : tr('Verify database owner', 'Database ပိုင်ရှင်အတည်ပြုရန်'),
            ),
            content: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  tr(
                    'Enter the database credentials again. No password is saved.',
                    'Database စကားဝှက်နှင့် key ကို ပြန်အတည်ပြုပါ။ စကားဝှက်ကို မသိမ်းပါ။',
                  ),
                ),
                TextField(
                  controller: pw,
                  obscureText: true,
                  autofocus: true,
                  decoration: InputDecoration(
                    labelText: tr('Master password', 'Master စကားဝှက်'),
                  ),
                ),
                TextField(
                  controller: key,
                  decoration: InputDecoration(
                    labelText: tr(
                      'Key file (if configured)',
                      'Key file (ရှိပါက)',
                    ),
                    suffixIcon: IconButton(
                      icon: const Icon(Icons.folder_open),
                      onPressed: () async {
                        final f = await openFile();
                        if (f != null) key.text = f.path;
                      },
                    ),
                  ),
                ),
              ],
            ),
            actions: [
              TextButton(
                onPressed: () => Navigator.pop(c, false),
                child: Text(tr('Cancel', 'ပယ်ဖျက်')),
              ),
              FilledButton(
                onPressed: () => Navigator.pop(c, true),
                child: Text(tr('Verify', 'အတည်ပြု')),
              ),
            ],
          ),
    );
    try {
      if (agreed != true) return false;
      setState(() => busy = true);
      try {
        await engine!.call('reauth', {
          'password': pw.text,
          'keyPath': key.text.trim(),
        });
        locked = false;
        lockPending = false;
        if (unlocking) {
          await refreshTables();
        }
        touch();
        return true;
      } catch (e) {
        locked = true;
        _clearData();
        if (mounted)
          ScaffoldMessenger.of(context).showSnackBar(
            SnackBar(
              content: Text(
                tr(
                  'Owner verification failed. Database locked.',
                  'ပိုင်ရှင်အတည်ပြုမှု မအောင်မြင်ပါ။ Database ပိတ်ထားပါသည်။',
                ),
              ),
            ),
          );
        return false;
      } finally {
        if (mounted) setState(() => busy = false);
      }
    } finally {
      pw.clear();
      pw.dispose();
      key.dispose();
    }
  }

  Future<void> work(Future<void> Function() f) async {
    if (busy) return;
    setState(() => busy = true);
    try {
      await f();
    } catch (e) {
      if (mounted)
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(
            content: Text(e.toString()),
            duration: const Duration(seconds: 6),
          ),
        );
    } finally {
      if (mounted) {
        setState(() => busy = false);
        if (lockPending && !locked) {
          lockPending = false;
          unawaited(lockDatabase());
        } else {
          touch();
        }
      }
    }
  }

  Future<Grid> run(
    String q, {
    List<Map<String, Object?>> params = const [],
    int limit = 501,
    bool readOnly = false,
  }) async {
    return Grid(
      await (engine ?? (throw StateError('Open a database first'))).call(
        'sql',
        {'sql': q, 'params': params, 'rowBudget': limit, 'readOnly': readOnly},
      ),
    );
  }

  Future<bool> confirm(String text) async =>
      await showDialog<bool>(
        context: context,
        builder:
            (c) => AlertDialog(
              title: Text(tr('Please confirm', 'အတည်ပြုပါ')),
              content: Text(text),
              actions: [
                TextButton(
                  onPressed: () => Navigator.pop(c, false),
                  child: Text(tr('Cancel', 'မလုပ်တော့ပါ')),
                ),
                FilledButton(
                  onPressed: () => Navigator.pop(c, true),
                  child: Text(tr('Continue', 'ဆက်လုပ်မည်')),
                ),
              ],
            ),
      ) ??
      false;
  Future<String?> nameDialog(String title, {String initial = ''}) async {
    final ctl = TextEditingController(text: initial);
    final v = await showDialog<String>(
      context: context,
      builder:
          (c) => AlertDialog(
            title: Text(title),
            content: TextField(
              controller: ctl,
              autofocus: true,
              decoration: InputDecoration(labelText: tr('Name', 'အမည်')),
            ),
            actions: [
              TextButton(
                onPressed: () => Navigator.pop(c),
                child: Text(tr('Cancel', 'ပယ်ဖျက်')),
              ),
              FilledButton(
                onPressed: () => Navigator.pop(c, ctl.text),
                child: Text(tr('Save', 'သိမ်းမည်')),
              ),
            ],
          ),
    );
    ctl.dispose();
    return v;
  }

  Future<void> openDialog(bool create) async {
    final p = TextEditingController(),
        pw = TextEditingController(),
        key = TextEditingController();
    var enc = true;
    final result = await showDialog<bool>(
      context: context,
      builder:
          (c) => StatefulBuilder(
            builder:
                (c, ss) => AlertDialog(
                  title: Text(
                    create
                        ? tr('Create database', 'Database ဖန်တီးရန်')
                        : tr('Open database', 'Database ဖွင့်ရန်'),
                  ),
                  content: SizedBox(
                    width: 500,
                    child: SingleChildScrollView(
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          TextField(
                            controller: p,
                            decoration: InputDecoration(
                              labelText: tr(
                                'Local .atomdb path',
                                'စက်ထဲရှိ .atomdb ဖိုင်လမ်းကြောင်း',
                              ),
                              suffixIcon: IconButton(
                                icon: const Icon(Icons.folder_open),
                                onPressed: () async {
                                  try {
                                    if (create) {
                                      final f = await getSaveLocation(
                                        suggestedName: 'database.atomdb',
                                      );
                                      if (f != null) p.text = f.path;
                                    } else {
                                      final f = await openFile(
                                        acceptedTypeGroups: [
                                          const XTypeGroup(
                                            label: 'ATOM DB',
                                            extensions: ['atomdb'],
                                          ),
                                        ],
                                      );
                                      if (f != null) p.text = f.path;
                                    }
                                  } catch (e) {
                                    if (c.mounted)
                                      ScaffoldMessenger.of(
                                        context,
                                      ).showSnackBar(
                                        SnackBar(
                                          content: Text(
                                            'Choose a local path manually: $e',
                                          ),
                                        ),
                                      );
                                  }
                                },
                              ),
                            ),
                          ),
                          SwitchListTile(
                            value: enc,
                            onChanged: create ? null : (v) => ss(() => enc = v),
                            title: Text(
                              tr('Encrypted at rest', 'Encrypted သိမ်းဆည်းမှု'),
                            ),
                          ),
                          if (!enc)
                            Text(
                              tr(
                                'Plaintext has no owner credential. Studio opens it read-only.',
                                'Plaintext ဖိုင်တွင် ပိုင်ရှင်အတည်ပြုမှု မရှိ၍ ဖတ်ရန်သီးသန့် ဖွင့်ပါမည်။',
                              ),
                            ),
                          if (enc) ...[
                            TextField(
                              controller: pw,
                              obscureText: true,
                              decoration: InputDecoration(
                                labelText: tr('Password', 'စကားဝှက်'),
                              ),
                            ),
                            TextField(
                              controller: key,
                              decoration: InputDecoration(
                                labelText: tr(
                                  'Optional 32-byte key file',
                                  'လိုအပ်မှ key file (32 bytes)',
                                ),
                                suffixIcon: IconButton(
                                  icon: const Icon(Icons.folder_open),
                                  onPressed: () async {
                                    final f = await openFile();
                                    if (f != null) key.text = f.path;
                                  },
                                ),
                              ),
                            ),
                          ],
                          const SizedBox(height: 12),
                          Text(
                            tr(
                              'Local database only. No sign-in required. Keep your password and key safe.',
                              'စက်ထဲတွင်သာ အသုံးပြုသည်။ အကောင့်ဝင်ရန် မလိုပါ။ စကားဝှက်နှင့် key ကို လုံခြုံစွာထားပါ။',
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                  actions: [
                    TextButton(
                      onPressed: () => Navigator.pop(c, false),
                      child: Text(tr('Cancel', 'ပယ်ဖျက်')),
                    ),
                    FilledButton(
                      onPressed: () => Navigator.pop(c, true),
                      child: Text(
                        create ? tr('Create', 'ဖန်တီး') : tr('Open', 'ဖွင့်'),
                      ),
                    ),
                  ],
                ),
          ),
    );
    try {
      if (result == true) {
        final filename = p.text.trim();
        if (filename.isEmpty)
          throw const FormatException('Local path required');
        if (enc && pw.text.isEmpty)
          throw const FormatException(
            'Password required for encrypted database',
          );
        await work(() async {
          engine ??= await EngineClient.start();
          await engine!.call('open', {
            'path': filename,
            'library': widget.nativeLibraryPath,
            'create': create,
            'encrypted': enc,
            'password': pw.text,
            'keyPath': key.text.trim(),
          });
          path = filename;
          encrypted = enc;
          locked = false;
          lockPending = false;
          selected = null;
          cursor = null;
          previous.clear();
          tableOffset = 0;
          data = Grid.empty();
          schema = Grid.empty();
          indexes = Grid.empty();
          checks = Grid.empty();
          foreign = Grid.empty();
          await refreshTables();
        });
      }
    } catch (e) {
      if (mounted)
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text(e.toString())));
    } finally {
      pw.clear();
      p.dispose();
      pw.dispose();
      key.dispose();
    }
  }

  Future<void> backupDialog(bool restore) async {
    if (!restore && encrypted && !await verifyOwner()) return;
    if (!mounted) return;
    if (!restore &&
        !encrypted &&
        !await confirm(
          tr(
            "This plaintext database cannot verify an owner. Create a new encrypted archive for migration?",
            "Plaintext DB မှာ ပိုင်ရှင်မစစ်နိုင်ပါ။ encrypted backup အသစ် ထုတ်မလား?",
          ),
        ))
      return;
    final archive = TextEditingController(),
        destination = TextEditingController(),
        archivePw = TextEditingController(),
        dbPw = TextEditingController(),
        archiveKey = TextEditingController(),
        dbKey = TextEditingController();
    Widget pathField(
      TextEditingController ctl,
      String label, {
      bool save = false,
      String? suggested,
    }) => TextField(
      controller: ctl,
      decoration: InputDecoration(
        labelText: label,
        suffixIcon: IconButton(
          icon: const Icon(Icons.folder_open),
          onPressed: () async {
            try {
              if (save) {
                final f = await getSaveLocation(suggestedName: suggested);
                if (f != null) ctl.text = f.path;
              } else {
                final f = await openFile();
                if (f != null) ctl.text = f.path;
              }
            } catch (e) {
              if (mounted)
                ScaffoldMessenger.of(context).showSnackBar(
                  SnackBar(content: Text('Enter a local path: $e')),
                );
            }
          },
        ),
      ),
    );
    final ok = await showDialog<bool>(
      context: context,
      builder:
          (c) => AlertDialog(
            title: Text(
              restore
                  ? tr('Restore encrypted backup', 'Backup ပြန်ဖြည်ရန်')
                  : tr('Create encrypted backup', 'Encrypted backup ထုတ်ရန်'),
            ),
            content: SizedBox(
              width: 540,
              child: SingleChildScrollView(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    if (restore)
                      pathField(archive, tr('Archive file', 'Backup ဖိုင်')),
                    pathField(
                      destination,
                      tr(
                        'New destination (never overwrites)',
                        'ဖိုင်အသစ် သိမ်းမည့်နေရာ',
                      ),
                      save: true,
                      suggested: restore ? 'restored.atomdb' : 'backup.atomenc',
                    ),
                    TextField(
                      controller: archivePw,
                      obscureText: true,
                      decoration: InputDecoration(
                        labelText: tr('Archive password', 'Backup စကားဝှက်'),
                      ),
                    ),
                    pathField(
                      archiveKey,
                      tr(
                        'Optional archive key file',
                        'Backup key file (လိုအပ်မှ)',
                      ),
                    ),
                    if (restore) ...[
                      TextField(
                        controller: dbPw,
                        obscureText: true,
                        decoration: InputDecoration(
                          labelText: tr(
                            'New database password',
                            'Database အသစ် စကားဝှက်',
                          ),
                        ),
                      ),
                      pathField(
                        dbKey,
                        tr(
                          'Optional new database key',
                          'Database key (လိုအပ်မှ)',
                        ),
                      ),
                    ],
                    const SizedBox(height: 12),
                    Text(
                      tr(
                        'The archive is authenticated. Restore creates a new encrypted file only; existing files are preserved.',
                        'Backup ကို authentication စစ်ဆေးမည်။ Restore သည် encrypted ဖိုင်အသစ်သာ ဖန်တီးပြီး မူရင်းဖိုင်များကို မဖျက်ပါ။',
                      ),
                    ),
                  ],
                ),
              ),
            ),
            actions: [
              TextButton(
                onPressed: () => Navigator.pop(c, false),
                child: Text(tr('Cancel', 'ပယ်ဖျက်')),
              ),
              FilledButton(
                onPressed: () => Navigator.pop(c, true),
                child: Text(
                  restore
                      ? tr('Restore', 'ပြန်ဖြည်')
                      : tr('Backup', 'Backup ထုတ်'),
                ),
              ),
            ],
          ),
    );
    try {
      if (ok == true)
        await work(() async {
          engine ??= await EngineClient.start();
          await engine!.call(restore ? 'restore' : 'backup', {
            'archive': archive.text.trim(),
            'destination': destination.text.trim(),
            'archivePassword': archivePw.text,
            'databasePassword': dbPw.text,
            'archiveKey': archiveKey.text.trim(),
            'databaseKey': dbKey.text.trim(),
          });
          if (mounted)
            ScaffoldMessenger.of(context).showSnackBar(
              SnackBar(
                content: Text(
                  restore
                      ? tr(
                        'Verified restore created. Open the new file.',
                        'Restore အောင်မြင်ပါပြီ။ ဖိုင်အသစ်ကို ဖွင့်ပါ။',
                      )
                      : tr(
                        'Encrypted backup created.',
                        'Encrypted backup ထုတ်ပြီးပါပြီ။',
                      ),
                ),
              ),
            );
        });
    } finally {
      archivePw.clear();
      dbPw.clear();
      for (final c in [
        archive,
        destination,
        archivePw,
        dbPw,
        archiveKey,
        dbKey,
      ]) {
        c.dispose();
      }
    }
  }

  Future<void> closeDatabase() async {
    await work(() async {
      await engine!.call('close');
      idle?.cancel();
      path = null;
      locked = false;
      lockPending = false;
      _clearData();
    });
  }

  Future<void> refreshTables() async {
    final newTables = await run(
      'SHOW TABLES LIMIT ${tableBatch + 1} OFFSET $tableOffset',
      limit: tableBatch + 1,
    );
    hasMoreTables = newTables.rows.length > tableBatch;
    if (hasMoreTables) newTables.rows.removeLast();
    tables = newTables;
    status = await run('SHOW STATUS');
  }

  Future<void> chooseTable(String name) async {
    selected = ident(name);
    cursor = null;
    previous.clear();
    tab = 0;
    await refreshSchema();
    await page(null);
  }

  Future<void> refreshSchema() async {
    final n = ident(selected!);
    schema = await run('DESCRIBE $n');
    indexes = await run('SHOW INDEXES FROM $n');
    checks = await run('SHOW CHECKS FROM $n');
    foreign = await run('SHOW FOREIGN KEYS FROM $n');
  }

  Future<void> page(String? start) async {
    final n = ident(selected!);
    final q =
        start == null
            ? 'SELECT * FROM $n ORDER BY id LIMIT ${pageSize + 1}'
            : 'SELECT * FROM $n WHERE id>? ORDER BY id LIMIT ${pageSize + 1}';
    final r = await run(
      q,
      params: start == null ? [] : [param('UNSIGNED', start)],
      limit: pageSize + 1,
    );
    hasNext = r.rows.length > pageSize;
    if (hasNext) r.rows.removeLast();
    data = r;
    cursor = start;
  }

  Future<void> createTable() async {
    if (!canWrite || !await verifyOwner() || !mounted) return;
    final name = TextEditingController();
    final drafts =
        <
          ({
            TextEditingController name,
            ValueNotifier<String> type,
            ValueNotifier<bool> nullable,
          })
        >[];
    void add() => drafts.add((
      name: TextEditingController(),
      type: ValueNotifier('TEXT'),
      nullable: ValueNotifier(true),
    ));
    add();
    var auto = true;
    final ok = await showDialog<bool>(
      context: context,
      builder:
          (c) => StatefulBuilder(
            builder:
                (c, ss) => AlertDialog(
                  title: Text(tr('Create table', 'Table ဖန်တီးရန်')),
                  content: SizedBox(
                    width: 650,
                    child: SingleChildScrollView(
                      child: Column(
                        children: [
                          TextField(
                            controller: name,
                            decoration: InputDecoration(
                              labelText: tr('Table name', 'Table အမည်'),
                            ),
                          ),
                          SwitchListTile(
                            title: Text(
                              tr(
                                'Automatic unsigned primary ID',
                                'အလိုအလျောက် Primary ID',
                              ),
                            ),
                            value: auto,
                            onChanged: (v) => ss(() => auto = v),
                          ),
                          const Divider(),
                          const Text('id · UNSIGNED PRIMARY KEY'),
                          for (var i = 0; i < drafts.length; i++)
                            Padding(
                              padding: const EdgeInsets.only(top: 8),
                              child: Wrap(
                                spacing: 8,
                                runSpacing: 8,
                                crossAxisAlignment: WrapCrossAlignment.center,
                                children: [
                                  SizedBox(
                                    width: 145,
                                    child: TextField(
                                      controller: drafts[i].name,
                                      decoration: const InputDecoration(
                                        labelText: 'Column',
                                      ),
                                    ),
                                  ),
                                  DropdownButton<String>(
                                    value: drafts[i].type.value,
                                    items:
                                        types
                                            .map(
                                              (t) => DropdownMenuItem(
                                                value: t,
                                                child: Text(t),
                                              ),
                                            )
                                            .toList(),
                                    onChanged:
                                        (v) =>
                                            ss(() => drafts[i].type.value = v!),
                                  ),
                                  Row(
                                    mainAxisSize: MainAxisSize.min,
                                    children: [
                                      Checkbox(
                                        value: drafts[i].nullable.value,
                                        onChanged:
                                            (v) => ss(
                                              () =>
                                                  drafts[i].nullable.value = v!,
                                            ),
                                      ),
                                      const Text('NULL'),
                                    ],
                                  ),
                                  IconButton(
                                    onPressed:
                                        drafts.length == 1
                                            ? null
                                            : () => ss(() {
                                              final x = drafts.removeAt(i);
                                              x.name.dispose();
                                              x.type.dispose();
                                              x.nullable.dispose();
                                            }),
                                    icon: const Icon(
                                      Icons.remove_circle_outline,
                                    ),
                                  ),
                                ],
                              ),
                            ),
                          TextButton.icon(
                            onPressed: () => ss(add),
                            icon: const Icon(Icons.add),
                            label: Text(tr('Add column', 'Column ထပ်ထည့်ရန်')),
                          ),
                        ],
                      ),
                    ),
                  ),
                  actions: [
                    TextButton(
                      onPressed: () => Navigator.pop(c, false),
                      child: Text(tr('Cancel', 'ပယ်ဖျက်')),
                    ),
                    FilledButton(
                      onPressed: () => Navigator.pop(c, true),
                      child: Text(tr('Create', 'ဖန်တီး')),
                    ),
                  ],
                ),
          ),
    );
    try {
      if (ok == true)
        await work(() async {
          final n = ident(name.text.trim());
          final parts = [
            'id UNSIGNED PRIMARY KEY${auto ? ' AUTOINCREMENT' : ''}',
          ];
          final seen = {'id'};
          for (final x in drafts) {
            final c = ident(x.name.text.trim());
            if (!seen.add(c)) throw const FormatException('Duplicate column');
            parts.add(
              '$c ${x.type.value}${x.nullable.value ? '' : ' NOT NULL'}',
            );
          }
          await run('CREATE TABLE $n(${parts.join(',')})');
          await refreshTables();
          await chooseTable(n);
        });
    } finally {
      name.dispose();
      for (final d in drafts) {
        d.name.dispose();
        d.type.dispose();
        d.nullable.dispose();
      }
    }
  }

  Future<void> editRow([RowData? old]) async {
    if (!canWrite) return;
    final cs = columns;
    final isEdit = old != null;
    final fields = List.generate(
      cs.length,
      (i) => TextEditingController(
        text:
            old == null
                ? ''
                : old[i]['type'] == 'NULL'
                ? ''
                : showCell(old[i]),
      ),
    );
    final nulls = List.generate(
      cs.length,
      (i) => old != null && old[i]['type'] == 'NULL',
    );
    final defaults = List.generate(
      cs.length,
      (i) => !isEdit && (cs[i].hasDefault || cs[i].auto),
    );
    final accepted = await showDialog<bool>(
      context: context,
      builder:
          (c) => StatefulBuilder(
            builder:
                (c, ss) => AlertDialog(
                  title: Text(
                    isEdit
                        ? tr('Edit record', 'Record ပြင်ရန်')
                        : tr('Insert record', 'Record ထည့်ရန်'),
                  ),
                  content: SizedBox(
                    width: 560,
                    child: SingleChildScrollView(
                      child: Column(
                        children: [
                          for (var i = 0; i < cs.length; i++)
                            Padding(
                              padding: const EdgeInsets.only(bottom: 12),
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(
                                    '${cs[i].name} · ${cs[i].type}',
                                    style: const TextStyle(
                                      fontWeight: FontWeight.w600,
                                    ),
                                  ),
                                  TextField(
                                    controller: fields[i],
                                    enabled:
                                        !(isEdit && cs[i].primary) &&
                                        !nulls[i] &&
                                        !defaults[i],
                                    maxLines:
                                        cs[i].type == 'JSON' ||
                                                cs[i].type == 'TEXT'
                                            ? 3
                                            : 1,
                                    decoration: InputDecoration(
                                      hintText:
                                          cs[i].type == 'BLOB'
                                              ? 'Hex bytes'
                                              : cs[i].type == 'TIMESTAMP'
                                              ? '2026-12-26T06:30:00Z'
                                              : null,
                                      border: const OutlineInputBorder(),
                                    ),
                                  ),
                                  Wrap(
                                    children: [
                                      if (cs[i].nullable && !cs[i].primary)
                                        FilterChip(
                                          label: const Text('SQL NULL'),
                                          selected: nulls[i],
                                          onSelected:
                                              (v) => ss(() => nulls[i] = v),
                                        ),
                                      if (!isEdit &&
                                          (cs[i].hasDefault || cs[i].auto))
                                        FilterChip(
                                          label: Text(
                                            cs[i].auto ? 'AUTO ID' : 'DEFAULT',
                                          ),
                                          selected: defaults[i],
                                          onSelected:
                                              (v) => ss(() => defaults[i] = v),
                                        ),
                                    ],
                                  ),
                                ],
                              ),
                            ),
                        ],
                      ),
                    ),
                  ),
                  actions: [
                    TextButton(
                      onPressed: () => Navigator.pop(c, false),
                      child: Text(tr('Cancel', 'ပယ်ဖျက်')),
                    ),
                    FilledButton(
                      onPressed: () => Navigator.pop(c, true),
                      child: Text(tr('Save', 'သိမ်းမည်')),
                    ),
                  ],
                ),
          ),
    );
    try {
      if (accepted == true)
        await work(() async {
          final n = ident(selected!);
          final vals = <Map<String, Object?>>[];
          final names = <String>[];
          for (var i = 0; i < cs.length; i++) {
            if (isEdit && cs[i].primary || !isEdit && defaults[i]) continue;
            names.add(ident(cs[i].name));
            vals.add(
              nulls[i] ? param('NULL', '') : param(cs[i].type, fields[i].text),
            );
          }
          if (isEdit) {
            if (names.isNotEmpty) {
              vals.add(param('UNSIGNED', showCell(old[0])));
              await run(
                'UPDATE $n SET ${names.map((x) => '$x=?').join(',')} WHERE id=?',
                params: vals,
              );
            }
          } else if (names.isEmpty) {
            await run('INSERT INTO $n(id) VALUES(DEFAULT)');
          } else {
            await run(
              'INSERT INTO $n(${names.join(',')}) VALUES(${List.filled(names.length, '?').join(',')})',
              params: vals,
            );
          }
          await refreshTables();
          await page(cursor);
        });
    } finally {
      for (final f in fields) {
        f.dispose();
      }
    }
  }

  Future<void> deleteRow(RowData r) async {
    final id = showCell(r[0]);
    if (!await confirm(
      tr('Delete record $id permanently?', 'Record $id ကို ဖျက်မလား?'),
    ))
      return;
    if (!await verifyOwner()) return;
    await work(() async {
      await run(
        'DELETE FROM ${ident(selected!)} WHERE id=?',
        params: [param('UNSIGNED', id)],
      );
      await refreshTables();
      await page(cursor);
    });
  }

  Future<void> renameTable() async {
    final n = await nameDialog(
      tr('Rename table', 'Table အမည်ပြောင်းရန်'),
      initial: selected!,
    );
    if (n != null && await verifyOwner())
      await work(() async {
        await run('ALTER TABLE ${ident(selected!)} RENAME TO ${ident(n)}');
        await refreshTables();
        await chooseTable(n);
      });
  }

  Future<void> dropTable() async {
    final n = selected!;
    if (!await confirm(
      tr(
        'DROP TABLE $n and all its rows? This cannot be undone in this Studio.',
        'Table $n နဲ့ record အားလုံးကို ဖျက်မလား?',
      ),
    ))
      return;
    if (!await verifyOwner()) return;
    await work(() async {
      await run('DROP TABLE ${ident(n)} RESTRICT');
      selected = null;
      data = Grid.empty();
      schema = Grid.empty();
      await refreshTables();
    });
  }

  Future<void> addColumn() async {
    final n = TextEditingController(), def = TextEditingController();
    String ty = 'TEXT';
    var nullable = true, useDefault = false;
    final ok = await showDialog<bool>(
      context: context,
      builder:
          (c) => StatefulBuilder(
            builder:
                (c, ss) => AlertDialog(
                  title: Text(tr('Add column', 'Column ထည့်ရန်')),
                  content: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      TextField(
                        controller: n,
                        decoration: const InputDecoration(
                          labelText: 'Column name',
                        ),
                      ),
                      DropdownButton<String>(
                        value: ty,
                        items:
                            types
                                .map(
                                  (x) => DropdownMenuItem(
                                    value: x,
                                    child: Text(x),
                                  ),
                                )
                                .toList(),
                        onChanged: (v) => ss(() => ty = v!),
                      ),
                      CheckboxListTile(
                        title: const Text('Allow NULL'),
                        value: nullable,
                        onChanged: (v) => ss(() => nullable = v!),
                      ),
                      CheckboxListTile(
                        title: const Text('Set default'),
                        value: useDefault,
                        onChanged: (v) => ss(() => useDefault = v!),
                      ),
                      if (useDefault)
                        TextField(
                          controller: def,
                          decoration: const InputDecoration(
                            labelText: 'Default value',
                          ),
                        ),
                    ],
                  ),
                  actions: [
                    TextButton(
                      onPressed: () => Navigator.pop(c, false),
                      child: Text(tr('Cancel', 'ပယ်ဖျက်')),
                    ),
                    FilledButton(
                      onPressed: () => Navigator.pop(c, true),
                      child: Text(tr('Add', 'ထည့်ရန်')),
                    ),
                  ],
                ),
          ),
    );
    try {
      if (ok == true && await verifyOwner())
        await work(() async {
          await run(
            'ALTER TABLE ${ident(selected!)} ADD COLUMN ${ident(n.text)} $ty${nullable ? '' : ' NOT NULL'}${useDefault ? ' DEFAULT ?' : ''}',
            params: useDefault ? [param(ty, def.text)] : [],
          );
          await refreshSchema();
          await page(cursor);
        });
    } finally {
      n.dispose();
      def.dispose();
    }
  }

  Future<void> createIndex() async {
    final name = TextEditingController();
    if (columns.length < 2) return;
    var col = columns[1].name, unique = false;
    final ok = await showDialog<bool>(
      context: context,
      builder:
          (c) => StatefulBuilder(
            builder:
                (c, ss) => AlertDialog(
                  title: Text(tr('Create index', 'Index ဖန်တီးရန်')),
                  content: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      TextField(
                        controller: name,
                        decoration: const InputDecoration(
                          labelText: 'Index name',
                        ),
                      ),
                      DropdownButton<String>(
                        value: col,
                        items:
                            columns
                                .where((c) => !c.primary)
                                .map(
                                  (c) => DropdownMenuItem(
                                    value: c.name,
                                    child: Text(c.name),
                                  ),
                                )
                                .toList(),
                        onChanged: (v) => ss(() => col = v!),
                      ),
                      CheckboxListTile(
                        title: const Text('UNIQUE'),
                        value: unique,
                        onChanged: (v) => ss(() => unique = v!),
                      ),
                    ],
                  ),
                  actions: [
                    TextButton(
                      onPressed: () => Navigator.pop(c, false),
                      child: Text(tr('Cancel', 'ပယ်ဖျက်')),
                    ),
                    FilledButton(
                      onPressed: () => Navigator.pop(c, true),
                      child: Text(tr('Create', 'ဖန်တီး')),
                    ),
                  ],
                ),
          ),
    );
    try {
      if (ok == true && await verifyOwner())
        await work(() async {
          await run(
            'CREATE ${unique ? 'UNIQUE ' : ''}INDEX ${ident(name.text)} ON ${ident(selected!)}(${ident(col)})',
          );
          await refreshSchema();
        });
    } finally {
      name.dispose();
    }
  }

  Future<void> runSql(bool analyze) async {
    final q =
        analyze
            ? 'EXPLAIN ANALYZE ${sqlText.text.trim()}'
            : sqlText.text.trim();
    if (q.isEmpty) return;
    if (!analyze &&
        RegExp(
          r'\b(DROP|DELETE|ALTER|UPDATE)\b',
          caseSensitive: false,
        ).hasMatch(q) &&
        !await confirm(
          tr(
            'This SQL may change or delete data. Run it?',
            'ဒီ SQL သည် data ပြောင်းလဲ/ဖျက်နိုင်သည်။ Run မလား?',
          ),
        ))
      return;
    final reads =
        RegExp(
          r'^\s*(SELECT|SHOW|DESCRIBE|EXPLAIN)\b',
          caseSensitive: false,
        ).hasMatch(q) &&
        !q.replaceFirst(RegExp(r';\s*$'), '').contains(';');
    if (encrypted && !reads && !await verifyOwner()) return;
    await work(() async {
      sqlResult = await run(q, readOnly: reads || !encrypted);
      history.insert(0, q);
      if (history.length > 30) history.removeLast();
      await refreshTables();
      if (selected != null &&
          tables.rows.any((r) => showCell(r[1]) == selected)) {
        await refreshSchema();
        await page(cursor);
      } else if (selected != null) {
        selected = null;
        data = Grid.empty();
      }
    });
  }

  Widget grid(Grid g, {bool editable = false, bool indexActions = false}) {
    if (g.columns.isEmpty)
      return Center(child: Text(tr('No result', 'ရလဒ် မရှိသေးပါ')));
    if (g.rows.isEmpty)
      return Center(child: Text(tr('No records', 'Record မရှိပါ')));
    return SingleChildScrollView(
      scrollDirection: Axis.horizontal,
      child: SingleChildScrollView(
        child: DataTable(
          columns: [
            for (final c in g.columns) DataColumn(label: Text(c)),
            if (editable || indexActions)
              const DataColumn(label: Text('Actions')),
          ],
          rows: [
            for (final r in g.rows)
              DataRow(
                cells: [
                  for (final c in r)
                    DataCell(
                      SizedBox(
                        width: 150,
                        child: Tooltip(
                          message:
                              showCell(c).length > 1024
                                  ? 'Large value: open record to inspect'
                                  : showCell(c),
                          child: Text(
                            showCell(c),
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                          ),
                        ),
                      ),
                    ),
                  if (editable)
                    DataCell(
                      Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          IconButton(
                            icon: const Icon(Icons.edit_outlined),
                            tooltip: 'Edit',
                            onPressed: canWrite ? () => editRow(r) : null,
                          ),
                          IconButton(
                            icon: const Icon(Icons.delete_outline),
                            tooltip: 'Delete',
                            onPressed: canWrite ? () => deleteRow(r) : null,
                          ),
                        ],
                      ),
                    ),
                  if (indexActions)
                    DataCell(
                      Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          IconButton(
                            icon: const Icon(Icons.refresh),
                            tooltip: 'Reindex',
                            onPressed:
                                !canWrite
                                    ? null
                                    : () async {
                                      if (await verifyOwner())
                                        await work(() async {
                                          await run(
                                            'REINDEX ${ident(showCell(r[0]))}',
                                          );
                                          await refreshSchema();
                                        });
                                    },
                          ),
                          IconButton(
                            icon: const Icon(Icons.delete_outline),
                            tooltip: 'Drop index',
                            onPressed:
                                !canWrite
                                    ? null
                                    : () async {
                                      if (await confirm(
                                            'Drop index ${showCell(r[0])}?',
                                          ) &&
                                          await verifyOwner())
                                        await work(() async {
                                          await run(
                                            'DROP INDEX ${ident(showCell(r[0]))}',
                                          );
                                          await refreshSchema();
                                        });
                                    },
                          ),
                        ],
                      ),
                    ),
                ],
              ),
          ],
        ),
      ),
    );
  }

  Widget sidebar() => Material(
    color: Theme.of(context).colorScheme.surfaceContainerLow,
    child: Column(
      children: [
        Padding(
          padding: const EdgeInsets.all(12),
          child: Row(
            children: [
              Expanded(
                child: Text(
                  tr('DATABASE EXPLORER', 'Database စီမံရန်'),
                  style: const TextStyle(
                    fontWeight: FontWeight.w700,
                    fontSize: 12,
                  ),
                ),
              ),
              IconButton(
                tooltip: 'Create table',
                onPressed: canWrite ? createTable : null,
                icon: const Icon(Icons.add_circle_outline),
              ),
            ],
          ),
        ),
        if (path != null)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12),
            child: Text(
              path!,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: Theme.of(context).textTheme.bodySmall,
            ),
          ),
        const Divider(),
        Expanded(
          child: ListView.builder(
            itemCount: tables.rows.length,
            itemBuilder: (c, i) {
              final r = tables.rows[i], n = showCell(r[1]);
              return ListTile(
                selected: selected == n,
                leading: const Icon(Icons.table_rows_outlined),
                title: Text(n),
                subtitle: Text('${showCell(r[2])} rows'),
                onTap: busy ? null : () => work(() => chooseTable(n)),
              );
            },
          ),
        ),
        Row(
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            IconButton(
              onPressed:
                  tableOffset == 0 || busy
                      ? null
                      : () => work(() async {
                        tableOffset -= tableBatch;
                        await refreshTables();
                      }),
              icon: const Icon(Icons.chevron_left),
            ),
            Text('${tableOffset + 1}–${tableOffset + tables.rows.length}'),
            IconButton(
              onPressed:
                  !hasMoreTables || busy
                      ? null
                      : () => work(() async {
                        tableOffset += tableBatch;
                        await refreshTables();
                      }),
              icon: const Icon(Icons.chevron_right),
            ),
          ],
        ),
      ],
    ),
  );
  String metric(String name) {
    for (final r in status.rows) {
      if (showCell(r[0]) == name) return showCell(r[1]);
    }
    return "—";
  }

  Widget metrics() => Wrap(
    spacing: 12,
    runSpacing: 8,
    children: [
      for (final m in [
        'tables',
        'physical_file_bytes',
        'encrypted',
        'generation',
      ])
        Card(
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  m.replaceAll('_', ' ').toUpperCase(),
                  style: Theme.of(context).textTheme.labelSmall,
                ),
                Text(
                  metric(m),
                  style: const TextStyle(
                    fontWeight: FontWeight.bold,
                    fontSize: 17,
                  ),
                ),
              ],
            ),
          ),
        ),
    ],
  );
  Widget tableView() {
    if (selected == null)
      return Center(
        child: Text(
          tr('Select a table or create one', 'Table ရွေးပါ သို့မဟုတ် ဖန်တီးပါ'),
        ),
      );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Wrap(
          spacing: 8,
          runSpacing: 4,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: [
            Text(selected!, style: Theme.of(context).textTheme.headlineSmall),
            TextButton.icon(
              onPressed: canWrite ? renameTable : null,
              icon: const Icon(Icons.drive_file_rename_outline),
              label: Text(tr('Rename', 'အမည်ပြောင်း')),
            ),
            TextButton.icon(
              onPressed: canWrite ? dropTable : null,
              icon: const Icon(Icons.delete_outline),
              label: Text(tr('Drop', 'ဖျက်ရန်')),
            ),
          ],
        ),
        Wrap(
          spacing: 6,
          children: [
            for (var i = 0; i < 4; i++)
              ChoiceChip(
                label: Text(
                  [
                    tr('Data', 'Data'),
                    tr('Schema', 'Schema'),
                    tr('Indexes', 'Index'),
                    tr('SQL', 'SQL'),
                  ][i],
                ),
                selected: tab == i,
                onSelected: busy ? null : (_) => setState(() => tab = i),
              ),
          ],
        ),
        const Divider(),
        if (tab == 0) ...[
          Wrap(
            spacing: 8,
            children: [
              FilledButton.icon(
                onPressed: canWrite ? () => editRow() : null,
                icon: const Icon(Icons.add),
                label: Text(tr('Insert record', 'Record ထည့်ရန်')),
              ),
              OutlinedButton.icon(
                onPressed: busy ? null : () => work(() => page(cursor)),
                icon: const Icon(Icons.refresh),
                label: Text(tr('Refresh', 'ပြန်ဖတ်')),
              ),
            ],
          ),
          Expanded(child: grid(data, editable: true)),
          Row(
            mainAxisAlignment: MainAxisAlignment.end,
            children: [
              Text('${data.rows.length} rows · keyset'),
              IconButton(
                onPressed:
                    previous.isEmpty || busy
                        ? null
                        : () => work(() async {
                          await page(previous.removeLast());
                        }),
                icon: const Icon(Icons.chevron_left),
              ),
              IconButton(
                onPressed:
                    !hasNext || busy
                        ? null
                        : () => work(() async {
                          previous.add(cursor);
                          await page(showCell(data.rows.last[0]));
                        }),
                icon: const Icon(Icons.chevron_right),
              ),
            ],
          ),
        ],
        if (tab == 1) ...[
          FilledButton.icon(
            onPressed: canWrite ? addColumn : null,
            icon: const Icon(Icons.add),
            label: Text(tr('Add column', 'Column ထည့်ရန်')),
          ),
          Expanded(
            child: ListView(
              children: [
                SizedBox(height: 260, child: grid(schema)),
                const Text('CHECK constraints'),
                SizedBox(height: 160, child: grid(checks)),
                const Text('Foreign keys'),
                SizedBox(height: 160, child: grid(foreign)),
              ],
            ),
          ),
        ],
        if (tab == 2) ...[
          FilledButton.icon(
            onPressed: canWrite ? createIndex : null,
            icon: const Icon(Icons.add),
            label: Text(tr('Create index', 'Index ဖန်တီးရန်')),
          ),
          Expanded(child: grid(indexes, indexActions: true)),
        ],
        if (tab == 3) Expanded(child: sqlView()),
      ],
    );
  }

  Widget sqlView() => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      TextField(
        controller: sqlText,
        minLines: 4,
        maxLines: 7,
        style: const TextStyle(fontFamily: 'monospace'),
        decoration: const InputDecoration(
          labelText: 'SQL editor',
          alignLabelWithHint: true,
          border: OutlineInputBorder(),
        ),
      ),
      Wrap(
        spacing: 8,
        children: [
          FilledButton.icon(
            onPressed: busy || path == null ? null : () => runSql(false),
            icon: const Icon(Icons.play_arrow),
            label: Text(tr('Run SQL', 'SQL အလုပ်လုပ်ရန်')),
          ),
          OutlinedButton(
            onPressed: busy || path == null ? null : () => runSql(true),
            child: const Text('EXPLAIN ANALYZE'),
          ),
          if (history.isNotEmpty)
            PopupMenuButton<String>(
              tooltip: 'Query history',
              onSelected: (q) => sqlText.text = q,
              itemBuilder:
                  (_) =>
                      history
                          .map(
                            (q) => PopupMenuItem(
                              value: q,
                              child: Text(
                                q,
                                maxLines: 2,
                                overflow: TextOverflow.ellipsis,
                              ),
                            ),
                          )
                          .toList(),
              icon: const Icon(Icons.history),
            ),
        ],
      ),
      Text('Last result · affected: ${sqlResult.affected}'),
      Expanded(child: grid(sqlResult)),
    ],
  );
  Future<void> integrityCheck() async {
    await work(() async {
      final r = await engine!.call('check');
      if (mounted)
        await showDialog(
          context: context,
          builder:
              (c) => AlertDialog(
                title: Text(
                  tr('Integrity check passed', 'Integrity စစ်ဆေးအောင်မြင်'),
                ),
                content: Text(
                  'Tables: ${r["tables"]}\nRecords: ${r["records"]}',
                ),
                actions: [
                  TextButton(
                    onPressed: () => Navigator.pop(c),
                    child: const Text('OK'),
                  ),
                ],
              ),
        );
    });
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      final wide = constraints.maxWidth >= 850;
      return Listener(
        onPointerDown: (_) => touch(),
        onPointerSignal: (_) => touch(),
        child: Scaffold(
          appBar: AppBar(
            title: Row(
              children: [
                Image.asset('assets/atomdb_icon.png', width: 30, height: 30),
                const SizedBox(width: 8),
                const Flexible(
                  child: Text(
                    'ATOM DB Studio',
                    overflow: TextOverflow.ellipsis,
                    maxLines: 1,
                  ),
                ),
              ],
            ),
            actions: [
              if (wide) ...[
                TextButton.icon(
                  onPressed: busy ? null : () => openDialog(false),
                  icon: const Icon(Icons.folder_open),
                  label: Text(tr('Open', 'ဖွင့်ရန်')),
                ),
                TextButton.icon(
                  onPressed: busy ? null : () => openDialog(true),
                  icon: const Icon(Icons.add_box_outlined),
                  label: Text(tr('New', 'အသစ်')),
                ),
                IconButton(
                  onPressed:
                      path == null || locked || busy ? null : integrityCheck,
                  icon: const Icon(Icons.verified_outlined),
                  tooltip: 'Integrity check',
                ),
                TextButton(
                  onPressed: () => setState(() => myanmar = !myanmar),
                  child: Text(myanmar ? 'EN' : 'မြန်မာ'),
                ),
              ],
              PopupMenuButton<String>(
                tooltip: tr('Database tools', 'Database Tools'),
                onSelected: (v) {
                  if (v == 'open')
                    openDialog(false);
                  else if (v == 'new')
                    openDialog(true);
                  else if (v == 'check')
                    integrityCheck();
                  else if (v == 'language')
                    setState(() => myanmar = !myanmar);
                  else if (v == 'backup')
                    backupDialog(false);
                  else if (v == 'restore')
                    backupDialog(true);
                  else if (v == 'close')
                    closeDatabase();
                  else if (v == 'lock')
                    lockDatabase();
                },
                itemBuilder:
                    (_) => [
                      if (!wide) ...[
                        PopupMenuItem(
                          value: 'open',
                          enabled: !busy,
                          child: Text(tr('Open database', 'Database ဖွင့်ရန်')),
                        ),
                        PopupMenuItem(
                          value: 'new',
                          enabled: !busy,
                          child: Text(
                            tr('Create database', 'Database ဖန်တီးရန်'),
                          ),
                        ),
                        PopupMenuItem(
                          value: 'check',
                          enabled: path != null && !locked && !busy,
                          child: Text(
                            tr('Integrity check', 'Integrity စစ်ဆေးရန်'),
                          ),
                        ),
                        PopupMenuItem(
                          value: 'language',
                          child: Text(myanmar ? 'English' : 'မြန်မာ'),
                        ),
                      ],
                      PopupMenuItem(
                        value: 'backup',
                        enabled: path != null && !locked && !busy,
                        child: Text(
                          tr('Encrypted backup', 'Encrypted backup ထုတ်ရန်'),
                        ),
                      ),
                      PopupMenuItem(
                        value: 'restore',
                        enabled: !busy,
                        child: Text(
                          tr('Restore verified backup', 'Backup ပြန်ဖြည်ရန်'),
                        ),
                      ),
                      PopupMenuItem(
                        value: 'lock',
                        enabled: path != null && encrypted && !locked && !busy,
                        child: Text(
                          tr('Lock database', 'Database lock လုပ်ရန်'),
                        ),
                      ),
                      PopupMenuItem(
                        value: 'close',
                        enabled: path != null && !busy,
                        child: Text(tr('Close database', 'Database ပိတ်ရန်')),
                      ),
                    ],
              ),
            ],
          ),
          drawer: wide ? null : Drawer(child: SafeArea(child: sidebar())),
          body: Column(
            children: [
              if (busy) const LinearProgressIndicator(),
              Expanded(
                child: Row(
                  children: [
                    if (wide) SizedBox(width: 248, child: sidebar()),
                    Expanded(
                      child: Padding(
                        padding: const EdgeInsets.all(16),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            if (path == null)
                              Expanded(
                                child: Center(
                                  child: Column(
                                    mainAxisSize: MainAxisSize.min,
                                    children: [
                                      Image.asset(
                                        'assets/atomdb_icon.png',
                                        width: 112,
                                        height: 112,
                                        fit: BoxFit.contain,
                                      ),
                                      Text(
                                        tr(
                                          'Your database. Your device.',
                                          'ကိုယ်ပိုင် Database၊ ကိုယ်ပိုင်စက်',
                                        ),
                                        style:
                                            Theme.of(
                                              context,
                                            ).textTheme.headlineMedium,
                                      ),
                                      const SizedBox(height: 8),
                                      Text(
                                        tr(
                                          'Open an existing .atomdb or create a new encrypted database.',
                                          'ရှိပြီးသား .atomdb ဖိုင်ဖွင့်ပါ သို့မဟုတ် Database အသစ်ဖန်တီးပါ။',
                                        ),
                                      ),
                                      const SizedBox(height: 20),
                                      FilledButton.icon(
                                        onPressed:
                                            busy
                                                ? null
                                                : () => openDialog(true),
                                        icon: const Icon(Icons.add),
                                        label: Text(
                                          tr(
                                            'Create database',
                                            'Database ဖန်တီးရန်',
                                          ),
                                        ),
                                      ),
                                    ],
                                  ),
                                ),
                              )
                            else if (locked)
                              Expanded(
                                child: Center(
                                  child: Column(
                                    mainAxisSize: MainAxisSize.min,
                                    children: [
                                      const Icon(Icons.lock_outline, size: 64),
                                      Text(
                                        tr(
                                          "Database locked",
                                          "Database ပိတ်လုံခြုံထားပါသည်",
                                        ),
                                      ),
                                      FilledButton(
                                        onPressed:
                                            busy
                                                ? null
                                                : () => verifyOwner(
                                                  unlocking: true,
                                                ),
                                        child: Text(
                                          tr("Unlock", "Unlock လုပ်ရန်"),
                                        ),
                                      ),
                                    ],
                                  ),
                                ),
                              )
                            else ...[
                              if (!encrypted)
                                Text(
                                  tr(
                                    "READ-ONLY · plaintext file has no owner proof",
                                    "READ-ONLY · Plaintext DB ပိုင်ရှင်အတည်ပြုမှု မရှိပါ",
                                  ),
                                ),
                              metrics(),
                              const SizedBox(height: 8),
                              if (selected == null)
                                OutlinedButton.icon(
                                  onPressed: () => setState(() => tab = 3),
                                  icon: const Icon(Icons.code),
                                  label: const Text('SQL editor'),
                                ),
                              Expanded(
                                child:
                                    selected == null && tab == 3
                                        ? sqlView()
                                        : tableView(),
                              ),
                            ],
                          ],
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      );
    },
  );
}
