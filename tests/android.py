#!/usr/bin/env python3
"""Turns the Android player's zip into an app, with free tools only. No Android Studio, and nothing from Google's website.
Needs: apt install aapt dx apksigner libandroid-23-java default-jdk-headless
  tests/android.py Player_Android.zip out.apk KEY.jks [package] [version] [number]
The password of the key is taken from KEYPASS. Android only updates an app signed with the same key, so keep it."""
import os, pathlib, re, shutil, subprocess, sys, tempfile, zipfile

project, out, key, *more = sys.argv[1:]
package, version, number = (more + ["", "0.0.1", "1"][len(more):])[:3]
SDK = pathlib.Path("/usr/lib/android-sdk")
JAR, DX = SDK / "platforms/android-23/android.jar", SDK / "build-tools/debian/dx"
T = pathlib.Path(tempfile.mkdtemp(prefix="apk-"))
run = lambda *a: subprocess.run([str(x) for x in a], check=True)

zipfile.ZipFile(project).extractall(T)
main = next(T.glob("*/app/src/main"))
java = next(main.rglob("Player.java"))
own = re.search(r"package (.*?);", java.read_text())[1]
package = package or own
java.write_text(java.read_text().replace(f"package {own};", f"package {package};"))
m = main / "AndroidManifest.xml"
# These tools are from Android 6, which has no "density" yet.
m.write_text(m.read_text().replace("<manifest ", f'<manifest package="{package}" ').replace("|density", ""))
run("aapt2", "compile", "--dir", main / "res", "-o", T / "res.zip")
run("aapt2", "link", "-o", T / "raw.apk", "-I", JAR, "--manifest", m, "-A", main / "assets", "--min-sdk-version", 26, "--target-sdk-version", 35, "--version-code", number, "--version-name", version, T / "res.zip")
(T / "classes").mkdir()
run("javac", "-nowarn", "-source", 8, "-target", 8, "-bootclasspath", JAR, "-d", T / "classes", java)
run(DX, "--dex", "--min-sdk-version=26", f"--output={T}/classes.dex", T / "classes")

# Android wants resources.arsc unsqueezed, starting at a multiple of 4.
with zipfile.ZipFile(T / "raw.apk") as a, zipfile.ZipFile(T / "even.apk", "w") as b:
    for name, data in [(i.filename, a.read(i)) for i in a.infolist()] + [("classes.dex", (T / "classes.dex").read_bytes())]:
        i = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
        i.compress_type = zipfile.ZIP_STORED if name == "resources.arsc" else zipfile.ZIP_DEFLATED
        if i.compress_type == zipfile.ZIP_STORED:
            i.extra = b"\0" * (-(b.fp.tell() + 30 + len(name)) % 4)
        b.writestr(i, data)
run("apksigner", "sign", "--ks", key, "--ks-pass", "env:KEYPASS", "--min-sdk-version", 26, "--out", out, T / "even.apk")
pathlib.Path(str(out) + ".idsig").unlink(missing_ok=True)
run("apksigner", "verify", "--min-sdk-version", 26, out)
shutil.rmtree(T)
print("Made", out, f"({package} {version}, {pathlib.Path(out).stat().st_size // 1024} KB)")
