# Disposable Android runtime QA, existing local SDK/NDK only. No Gradle/network downloads.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$SourceZip,
    [Parameter(Mandatory)][string]$Vendor,
    [Parameter(Mandatory)][string]$Work,
    [string]$SourceSha256='bc1bbea9d317e4130db39b8b579e0672e3ec64d16f4464c518760c9f75012340',
    [string]$Sdk="$env:LOCALAPPDATA\Android\Sdk",
    [string]$NdkVersion='28.2.13676358',
    [string]$BuildToolsVersion='36.1.0',
    [int]$CompileApi=36,
    [ValidateSet('x86_64','arm64-v8a')][string]$Abi='x86_64',
    [int]$MinApi=23,
    [string]$RustBin="$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-msvc\bin",
    [string]$JavaHome=$env:JAVA_HOME,
    [string]$PythonExe='python.exe',
    [string]$Serial,
    [switch]$BuildOnly
)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$false
function Run([string]$Exe, [string[]]$Arguments, [string]$Label) {
    & $Exe @Arguments
    if($LASTEXITCODE -ne 0){throw "$Label failed (exit $LASTEXITCODE)"}
}
function Capture([string]$Exe, [string[]]$Arguments, [string]$Label) {
    $out=@(& $Exe @Arguments)
    if($LASTEXITCODE -ne 0){throw "$Label failed (exit $LASTEXITCODE)"}
    return $out
}
function ExistingFile([string]$Path) {
    if(-not(Test-Path -LiteralPath $Path -PathType Leaf)){throw "Missing installed tool/file: $Path"}
    return (Resolve-Path -LiteralPath $Path).Path
}
$Work=[IO.Path]::GetFullPath($Work)
if(Test-Path -LiteralPath $Work){throw "QA workspace already exists; refuse overwrite: $Work"}
if([IO.Path]::GetPathRoot($Work).ToUpperInvariant() -eq 'C:\'){throw 'Use a fresh non-system drive QA workspace'}
if((Get-PSDrive C).Free -lt 1GB){throw 'System disk has less than 1 GiB free; stop'}
$SourceZip=ExistingFile $SourceZip
$actual=(Get-FileHash -LiteralPath $SourceZip -Algorithm SHA256).Hash.ToLowerInvariant()
if($actual -ne $SourceSha256.ToLowerInvariant()){throw 'Source ZIP SHA-256 mismatch'}
$Vendor=(Resolve-Path -LiteralPath $Vendor).Path
$Sdk=(Resolve-Path -LiteralPath $Sdk).Path
$sample=Join-Path $PSScriptRoot 'android_runtime_smoke_app'
$manifest=ExistingFile (Join-Path $sample 'AndroidManifest.xml')
$appJava=ExistingFile (Join-Path $sample 'src\org\mratom\atomdbqa\runtime61116092\MainActivity.java')
$capsC=ExistingFile (Join-Path $sample 'native\qa_caps.c')
$adb=ExistingFile (Join-Path $Sdk 'platform-tools\adb.exe')
$buildTools=Join-Path $Sdk "build-tools\$BuildToolsVersion"
$aapt=ExistingFile (Join-Path $buildTools 'aapt2.exe')
$d8=ExistingFile (Join-Path $buildTools 'd8.bat')
$zipalign=ExistingFile (Join-Path $buildTools 'zipalign.exe')
$signer=ExistingFile (Join-Path $buildTools 'apksigner.bat')
$androidJar=ExistingFile (Join-Path $Sdk "platforms\android-$CompileApi\android.jar")
$clangBin=Join-Path $Sdk "ndk\$NdkVersion\toolchains\llvm\prebuilt\windows-x86_64\bin"
$clang=ExistingFile (Join-Path $clangBin 'clang.exe')
$readelf=ExistingFile (Join-Path $clangBin 'llvm-readelf.exe')
$archiver=ExistingFile (Join-Path $clangBin 'llvm-ar.exe')
$cargo=ExistingFile (Join-Path $RustBin 'cargo.exe')
$rustc=ExistingFile (Join-Path $RustBin 'rustc.exe')
$javac=ExistingFile (Join-Path $JavaHome 'bin\javac.exe')
$jar=ExistingFile (Join-Path $JavaHome 'bin\jar.exe')
$keytool=ExistingFile (Join-Path $JavaHome 'bin\keytool.exe')
$triple=if($Abi -eq 'x86_64'){'x86_64-linux-android'}else{'aarch64-linux-android'}
$targetDir=Join-Path (Split-Path -Parent $RustBin) "lib\rustlib\$triple"
if(-not(Test-Path -LiteralPath $targetDir -PathType Container)){throw "Rust target not installed: $triple; do not download without permission"}
$package='org.mratom.atomdbqa.runtime61116092'
if(-not $BuildOnly){
    if($Serial -notmatch '^emulator-[0-9]+$'){throw 'Explicit existing emulator-NNNN serial required; no physical device targeting'}
    $qemu=(Capture $adb @('-s',$Serial,'shell','getprop','ro.kernel.qemu') 'emulator property') -join ''
    $bootQemu=(Capture $adb @('-s',$Serial,'shell','getprop','ro.boot.qemu') 'emulator boot property') -join ''
    if($qemu.Trim() -ne '1' -and $bootQemu.Trim() -ne '1'){throw 'Target is not a confirmed emulator'}
    $boot=(Capture $adb @('-s',$Serial,'shell','getprop','sys.boot_completed') 'boot completion') -join ''
    if($boot.Trim() -ne '1'){throw 'Emulator has not booted'}
    $deviceAbi=(Capture $adb @('-s',$Serial,'shell','getprop','ro.product.cpu.abi') 'emulator ABI') -join ''
    if($deviceAbi.Trim() -ne $Abi){throw "Requested ABI $Abi differs from emulator $deviceAbi"}
    $deviceApi=(Capture $adb @('-s',$Serial,'shell','getprop','ro.build.version.sdk') 'emulator API') -join ''
    if([int]$deviceApi.Trim() -lt $MinApi){throw 'Emulator below minimum API'}
    $existing=@(& $adb -s $Serial shell pm path $package)
    if(($existing -join '') -match 'package:'){throw 'QA package already exists; refuse overwrite or app-data deletion'}
}
New-Item -ItemType Directory -Path $Work|Out-Null
foreach($d in @('source','temp','cargo-home','classes','dex','lib')){New-Item -ItemType Directory -Path (Join-Path $Work $d)|Out-Null}
$env:TEMP=Join-Path $Work 'temp'; $env:TMP=$env:TEMP; $env:TMPDIR=$env:TEMP
$env:ANDROID_HOME=$Sdk; $env:ANDROID_SDK_ROOT=$Sdk; $env:JAVA_HOME=$JavaHome
$env:CARGO_HOME=Join-Path $Work 'cargo-home'; $env:CARGO_TARGET_DIR=Join-Path $Work 'target'
$env:RUSTC=$rustc; $env:CARGO_BUILD_JOBS='1'; $env:CARGO_INCREMENTAL='0'
$env:CARGO_PROFILE_RELEASE_LTO='false'; $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS='8'
$env:PATH="$RustBin;$clangBin;$(Join-Path $JavaHome 'bin');$env:PATH"
$env:PYTHONDONTWRITEBYTECODE='1'; $env:PYTHONUTF8='1'
$tomlVendor=$Vendor.Replace('\','/')
if($tomlVendor.Contains('"')){throw 'Invalid vendor path'}
@"
[source.crates-io]
replace-with = "vendored-sources"
[source.vendored-sources]
directory = "$tomlVendor"
[net]
offline = true
"@ | Set-Content -LiteralPath (Join-Path $env:CARGO_HOME 'config.toml') -Encoding utf8NoBOM
$envTriple=$triple.ToUpperInvariant().Replace('-','_')
Set-Item -Path "Env:CARGO_TARGET_${envTriple}_LINKER" -Value $clang
Set-Item -Path "Env:CARGO_TARGET_${envTriple}_RUSTFLAGS" -Value "-C link-arg=--target=$triple$MinApi"
Set-Item -Path ("Env:AR_"+$triple.Replace('-','_')) -Value $archiver
$source=Join-Path $Work 'source'
Run 'tar.exe' @('-xf',$SourceZip,'-C',$source) 'extract exact source'
$javaSdk=ExistingFile (Join-Path $source 'sdk\android\java\com\atomdb\AtomDatabase.java')
$jniC=ExistingFile (Join-Path $source 'sdk\android\native\atomdb_jni.c')
$header=ExistingFile (Join-Path $source 'include\atomdb.h')
$include=Split-Path -Parent $header
$libDir=Join-Path $Work "lib\$Abi";New-Item -ItemType Directory -Path $libDir|Out-Null
Push-Location -LiteralPath $source
try { Run $cargo @('build','--release','--locked','--offline','--no-default-features','--lib','--target',$triple) 'Rust Android library' }
finally { Pop-Location }
$rustSo=ExistingFile (Join-Path $env:CARGO_TARGET_DIR "$triple\release\libatomdb.so")
Copy-Item -LiteralPath $rustSo -Destination (Join-Path $libDir 'libatomdb.so')
$common=@("--target=$triple$MinApi",'-std=c11','-fPIC','-shared','-O2','-Wall','-Wextra','-Werror',"-I$include","-L$libDir",'-Wl,--no-undefined')
Run $clang ($common+@($jniC,'-latomdb','-Wl,-soname,libatomdb_jni.so','-o',(Join-Path $libDir 'libatomdb_jni.so'))) 'Android JNI bridge'
Run $clang ($common+@($capsC,'-latomdb','-Wl,-soname,libatomdb_qa_caps.so','-o',(Join-Path $libDir 'libatomdb_qa_caps.so'))) 'QA capability bridge'
foreach($so in (Get-ChildItem -LiteralPath $libDir -File -Filter '*.so')){
    Run $readelf @('-h','-d',$so.FullName) "ELF header/dependencies $($so.Name)"
    Get-FileHash -LiteralPath $so.FullName -Algorithm SHA256|Format-List
}
$classes=Join-Path $Work 'classes'; $classesJar=Join-Path $Work 'classes.jar'
Run $javac @('--release','8','-encoding','UTF-8','-classpath',$androidJar,'-d',$classes,$javaSdk,$appJava) 'compile Android Java SDK and smoke'
Run $jar @('cf',$classesJar,'-C',$classes,'.') 'class archive'
$dex=Join-Path $Work 'dex'
Run $d8 @('--min-api',"$MinApi",'--lib',$androidJar,'--output',$dex,$classesJar) 'D8 dex'
$base=Join-Path $Work 'unsigned.apk'
Run $aapt @('link','-o',$base,'--manifest',$manifest,'-I',$androidJar,'--min-sdk-version',"$MinApi",'--target-sdk-version',"$CompileApi",'--version-code','1','--version-name','0.4.0-qa') 'AAPT2 manifest link'
$zipScript=@'
import pathlib,sys,zipfile
root=pathlib.Path(sys.argv[1]); apk=root/"unsigned.apk"
with zipfile.ZipFile(apk,"a",compression=zipfile.ZIP_STORED) as out:
    for p in sorted((root/"dex").glob("classes*.dex")):
        out.write(p,p.name)
    for p in sorted((root/"lib").rglob("*.so")):
        out.write(p,p.relative_to(root).as_posix())
with zipfile.ZipFile(apk) as z:
    assert z.testzip() is None and "classes.dex" in z.namelist()
'@
Run $PythonExe @('-B','-c',$zipScript,$Work) 'assemble APK'
$aligned=Join-Path $Work 'aligned.apk'; $apk=Join-Path $Work 'ATOM-DB-Android-Disposable-QA.apk'
Run $zipalign @('-P','16','-f','4',$base,$aligned) 'zip alignment'
$ks=Join-Path $Work 'disposable-qa-signing.jks'
Run $keytool @('-genkeypair','-noprompt','-keystore',$ks,'-storetype','JKS','-storepass','atomdbqa','-keypass','atomdbqa','-alias','atomdbqa','-dname','CN=Disposable ATOM DB QA','-keyalg','RSA','-keysize','2048','-validity','365') 'disposable debug signing key'
Run $signer @('sign','--ks',$ks,'--ks-key-alias','atomdbqa','--ks-pass','pass:atomdbqa','--key-pass','pass:atomdbqa','--out',$apk,$aligned) 'sign development-only APK'
Run $signer @('verify','--verbose','--print-certs',$apk) 'verify APK signature'
Get-FileHash -LiteralPath $apk -Algorithm SHA256|Format-List
if($BuildOnly){'BUILD_ONLY: no Android runtime result'; return}
# Recheck target immediately before action. Do not modify a physical phone.
$qemu=(Capture $adb @('-s',$Serial,'shell','getprop','ro.kernel.qemu') 'emulator identity') -join ''
$bootQemu=(Capture $adb @('-s',$Serial,'shell','getprop','ro.boot.qemu') 'emulator identity') -join ''
if($qemu.Trim() -ne '1' -and $bootQemu.Trim() -ne '1'){throw 'emulator identity changed'}
$existing=@(& $adb -s $Serial shell pm path $package)
if(($existing -join '') -match 'package:'){throw 'QA package now exists; refuse overwrite'}
Run $adb @('-s',$Serial,'install',$apk) 'install disposable QA APK'
$run=[Guid]::NewGuid().ToString('N')
Run $adb @('-s',$Serial,'shell','am','start','-W','-n',"$package/.MainActivity",'--es','run_id',$run) 'launch actual Android Activity'
$log=Join-Path $Work 'runtime.log'
for($i=0;$i -lt 120;$i++){
    $lines=@(Capture $adb @('-s',$Serial,'logcat','-d','-v','brief','-s','ATOMDB_ANDROID_QA:I','*:S') 'read QA log without clearing')
    $lines|Set-Content -LiteralPath $log -Encoding utf8NoBOM
    $text=$lines -join "`n"
    if($text -match "FAIL run=$run"){Write-Output $text; throw 'Android JNI runtime smoke failed'}
    if($text -match "PASS run=$run") {Write-Output ($lines|Where-Object {$_ -match "PASS run=$run"}); 'ACTUAL_ANDROID_RUNTIME_PASS=true'; return}
    Start-Sleep -Seconds 2
}
throw "Timed out waiting for actual runtime PASS; inspect $log"
