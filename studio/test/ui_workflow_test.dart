import 'dart:io';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:atom_db_studio/main.dart';

void main() {
  final native = Platform.environment['ATOMDB_NATIVE_LIBRARY'];
  testWidgets(
    'real GUI creates encrypted DB, table and rows, edits, deletes and owner locks',
    (tester) async {
      tester.view.physicalSize = const Size(1280, 900);
      tester.view.devicePixelRatio = 1;
      final d = Directory.systemTemp.createTempSync('atom_studio_ui_');
      final file = '${d.path}/studio.atomdb';
      Future<void> waitFor(Finder finder) async {
        for (var i = 0; i < 100; i++) {
          if (finder.evaluate().isNotEmpty) {
            await tester.pump(const Duration(milliseconds: 250));
            return;
          }
          await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 80)),
          );
          await tester.pump(const Duration(milliseconds: 16));
        }
        debugPrint(
          "Visible: ${tester.widgetList<Text>(find.byType(Text)).map((t) => t.data).join(' | ')}",
        );
        expect(finder, findsWidgets);
      }

      Finder dialog(String title) => find.ancestor(
        of: find.text(title),
        matching: find.byType(AlertDialog),
      );
      Finder fields(String title) =>
          find.descendant(of: dialog(title), matching: find.byType(TextField));
      Finder button(String title, String label) => find.descendant(
        of: dialog(title),
        matching: find.widgetWithText(FilledButton, label),
      );
      Future<void> type(String title, int i, String text) async {
        final f = fields(title).at(i);
        await tester.ensureVisible(f);
        await tester.enterText(f, text);
        await tester.pump();
        expect(tester.widget<TextField>(f).controller!.text, text);
      }

      Future<void> owner() async {
        const title = 'Verify database owner';
        await waitFor(dialog(title));
        await type(title, 0, 'fixture-owner');
        await tester.tap(button(title, 'Verify'));
        await tester.pump(const Duration(milliseconds: 250));
      }

      try {
        await tester.pumpWidget(AtomStudio(nativeLibraryPath: native));
        await tester.tap(find.text('Create database'));
        await tester.pumpAndSettle();
        await waitFor(dialog('Create database'));
        await type('Create database', 0, file);
        await type('Create database', 1, 'fixture-owner');
        await tester.tap(button('Create database', 'Create'));
        await tester.pump(const Duration(milliseconds: 250));
        await waitFor(find.text('TABLES'));
        await tester.tap(find.byTooltip('Create table'));
        await tester.pumpAndSettle();
        await owner();
        await waitFor(dialog('Create table'));
        await type('Create table', 0, 'notes');
        await type('Create table', 1, 'body');
        await tester.tap(button('Create table', 'Create'));
        await tester.pump(const Duration(milliseconds: 250));
        await waitFor(find.text('Insert record'));
        await tester.tap(find.text('Insert record'));
        await tester.pumpAndSettle();
        await waitFor(dialog('Insert record'));
        await type('Insert record', 1, 'hello-world');
        await tester.tap(button('Insert record', 'Save'));
        await tester.pump(const Duration(milliseconds: 250));
        await waitFor(
          find.descendant(
            of: find.byType(DataTable),
            matching: find.text('hello-world'),
          ),
        );
        await waitFor(find.byTooltip('Edit'));
        await tester.tap(find.byTooltip('Edit'));
        await tester.pumpAndSettle();
        await waitFor(dialog('Edit record'));
        await type('Edit record', 1, 'updated-row');
        await tester.tap(button('Edit record', 'Save'));
        await tester.pump(const Duration(milliseconds: 250));
        await waitFor(
          find.descendant(
            of: find.byType(DataTable),
            matching: find.text('updated-row'),
          ),
        );
        await waitFor(find.byTooltip('Delete'));
        await tester.tap(find.byTooltip('Delete'));
        await tester.pumpAndSettle();
        await tester.tap(button('Please confirm', 'Continue'));
        await tester.pumpAndSettle();
        await owner();
        await waitFor(find.text('No records'));
        await tester.tap(find.byTooltip('Database tools'));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Lock database'));
        await tester.pump(const Duration(milliseconds: 250));
        await waitFor(find.text('Database locked'));
        await tester.tap(find.widgetWithText(FilledButton, 'Unlock'));
        await tester.pumpAndSettle();
        await waitFor(dialog('Unlock database'));
        await type('Unlock database', 0, 'wrong-owner');
        await tester.tap(button('Unlock database', 'Verify'));
        await tester.pump(const Duration(milliseconds: 250));
        await waitFor(find.text('Owner verification failed. Database locked.'));
        expect(tester.takeException(), isNull);
      } finally {
        await tester.pumpWidget(const SizedBox.shrink());
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 500)),
        );
        if (d.existsSync()) d.deleteSync(recursive: true);
        tester.view.resetPhysicalSize();
        tester.view.resetDevicePixelRatio();
      }
    },
    skip: native == null,
    timeout: const Timeout(Duration(minutes: 2)),
  );
}
