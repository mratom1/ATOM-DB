# Exported JNI symbol and callback lookup names are part of this SDK contract.
-keep class com.atomdb.AtomDatabase { *; }
-keep class com.atomdb.AtomDatabase$* { *; }
-keepclassmembers class * implements com.atomdb.AtomDatabase$RawVisitor {
    boolean visit(long, byte[]);
}
-keepclassmembers class * implements com.atomdb.AtomDatabase$SqlVisitor {
    boolean visit(com.atomdb.AtomDatabase$Event);
}
