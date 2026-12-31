#!/bin/bash
# Build libjnidispatch.dylib for iOS arm64 from upstream java-native-access/jna.
#
# Usage (macOS with Xcode + JDK):
#   JNA_TAG=5.19.1 scripts/ios-tools/build_jnidispatch_ios.sh /path/to/libjnidispatch.dylib
#
# Env:
#   JNA_TAG      JNA git tag (e.g. 5.13.0 for ABI 6.1.6, 5.19.1 for ABI 7.0.4)
#   MIN_IOS      Minimum iOS deployment target (default: 14.0)
#   WORKDIR      Optional scratch directory (defaults to mktemp -d)
#   JNI_INCLUDE  Optional JDK include dir containing jni.h and darwin/jni_md.h
set -euo pipefail

JNA_TAG="${JNA_TAG:-5.19.1}"
MIN_IOS="${MIN_IOS:-14.0}"
OUT="${1:?usage: build_jnidispatch_ios.sh <output.dylib>}"
case "$OUT" in
  /*) ;;
  *) OUT="$PWD/$OUT" ;;
esac
mkdir -p "$(dirname "$OUT")"

CLEAN_WORKDIR=0
if [ -z "${WORKDIR:-}" ]; then
  WORKDIR="$(mktemp -d)"
  CLEAN_WORKDIR=1
fi
cleanup() {
  if [ "$CLEAN_WORKDIR" = "1" ]; then
    rm -rf "$WORKDIR"
  fi
}
trap cleanup EXIT

mkdir -p "$WORKDIR"
cd "$WORKDIR"

if [ ! -d jna ]; then
  git clone -q --depth 1 --branch "$JNA_TAG" https://github.com/java-native-access/jna.git
fi
N="$PWD/jna/native"
F="$N/libffi"

# Authoritative jni.major/minor/revision/md5 live in common.xml (JNA >= 5.15)
# or build.xml (JNA <= 5.14). Never use native/Makefile's stale defaults.
PROP_FILE="jna/build.xml"
if [ -f "jna/common.xml" ] && grep -q 'name="jni.major"' jna/common.xml; then
  PROP_FILE="jna/common.xml"
fi
major=$(sed -n 's/.*name="jni\.major" value="\([0-9]*\)".*/\1/p' "$PROP_FILE" | head -1)
minor=$(sed -n 's/.*name="jni\.minor" value="\([0-9]*\)".*/\1/p' "$PROP_FILE" | head -1)
rev=$(sed -n 's/.*name="jni\.revision" value="\([0-9]*\)".*/\1/p' "$PROP_FILE" | head -1)
md5=$(sed -n 's/.*name="jni\.md5" value="\([0-9a-f]*\)".*/\1/p' "$PROP_FILE" | head -1)
if [ -z "$major" ] || [ -z "$minor" ] || [ -z "$rev" ] || [ -z "$md5" ]; then
  echo "[jnidispatch] ERROR: failed to parse jni version/md5 from $PROP_FILE" >&2
  exit 1
fi
JNI_VERSION="$major.$minor.$rev"
echo "[jnidispatch] JNA $JNA_TAG -> native $JNI_VERSION (md5 $md5)"

# Locate JDK for javac -h and JNI headers
if [ -z "${JNI_INCLUDE:-}" ]; then
  if [ -n "${JAVA_HOME:-}" ] && [ -d "${JAVA_HOME}/include" ]; then
    JH="$JAVA_HOME"
  elif command -v /usr/libexec/java_home >/dev/null 2>&1; then
    JH="$(/usr/libexec/java_home)"
  else
    JH="$(dirname "$(dirname "$(python3 -c 'import os,shutil; print(os.path.realpath(shutil.which("javac")))')")")"
  fi
  JNI_INCLUDE="$JH/include"
  JAVAC_BIN="$JH/bin/javac"
else
  JAVAC_BIN="$(command -v javac)"
fi
test -f "$JNI_INCLUDE/jni.h" || { echo "[jnidispatch] ERROR: missing $JNI_INCLUDE/jni.h" >&2; exit 1; }

HDR="$PWD/hdr"
rm -rf "$HDR" "$PWD/cls"
mkdir -p "$HDR" "$PWD/cls"
# shellcheck disable=SC2046
"$JAVAC_BIN" --release 8 -sourcepath jna/src -h "$HDR" -d "$PWD/cls" -nowarn -proc:none \
  $(find jna/src -name '*.java' -path '*com/sun/jna/*' ! -path '*/platform/*')

# Legacy JNA tags (e.g. 4.4.0) have no native methods or @Native annotations in
# Function.java, so javac -h omits com_sun_jna_Function.h (which javah used to
# emit for static final int constants). Synthesize it directly from Function.java.
if [ ! -f "$HDR/com_sun_jna_Function.h" ]; then
  python3 - "$PWD/jna/src/com/sun/jna/Function.java" "$HDR/com_sun_jna_Function.h" <<'PYEOF'
import re, sys
src, dst = sys.argv[1], sys.argv[2]
text = open(src, encoding="utf-8").read()
lines = ["#ifndef _Included_com_sun_jna_Function", "#define _Included_com_sun_jna_Function"]
for m in re.finditer(r"\bstatic\s+final\s+int\s+([A-Z0-9_]+)\s*=\s*(0x[0-9a-fA-F]+|[0-9]+)\s*;", text):
    name, val = m.group(1), int(m.group(2), 0)
    lines.append(f"#define com_sun_jna_Function_{name} {val}L")
lines.append("#endif")
open(dst, "w", encoding="utf-8").write("\n".join(lines) + "\n")
PYEOF
fi

# Generate libffi darwin_ios sources (no autotools needed for arm64 slice).
# Legacy JNA tags (e.g. 4.4.0 for MC 1.12.2, ABI 5.1.0) ship libffi 3.1 whose
# generator lacks modern iOS arm64 / tramp.c; fall back to JNA 5.13.0's libffi
# while keeping JNA 4.4.0's dispatch.c/callback.c and JNI version/md5.
( cd "$F" && python3 generate-darwin-source-and-headers.py --only-ios >/dev/null 2>&1 || true )
if [ ! -f "$F/darwin_ios/src/aarch64/ffi_arm64.c" ] || [ ! -f "$F/darwin_common/src/tramp.c" ]; then
  echo "[jnidispatch] $JNA_TAG bundled libffi lacks modern darwin_ios arm64; fetching libffi from JNA 5.13.0"
  if [ ! -d "$WORKDIR/jna-ffi" ]; then
    git clone -q --depth 1 --branch 5.13.0 https://github.com/java-native-access/jna.git "$WORKDIR/jna-ffi"
  fi
  F="$WORKDIR/jna-ffi/native/libffi"
  ( cd "$F" && python3 generate-darwin-source-and-headers.py --only-ios >/dev/null 2>&1 || true )
fi
test -f "$F/darwin_ios/src/aarch64/ffi_arm64.c" || {
  echo "[jnidispatch] ERROR: libffi iOS arm64 sources not generated" >&2
  exit 1
}

W="$PWD/work"
rm -rf "$W"
mkdir -p "$W/inc" "$W/obj"
SDK="$(xcrun --sdk iphoneos --show-sdk-path)"
CC=(xcrun --sdk iphoneos clang -arch arm64 "-miphoneos-version-min=$MIN_IOS" -isysroot "$SDK")

sed -e 's/@VERSION@/3.4.4/' -e 's/@TARGET@/AARCH64/' -e 's/@HAVE_LONG_DOUBLE@/0/' \
    -e 's/@HAVE_LONG_DOUBLE_VARIANT@/0/' -e 's/@FFI_EXEC_TRAMPOLINE_TABLE@/1/' \
    "$F/include/ffi.h.in" > "$W/inc/ffi.h"
cp "$F/src/aarch64/ffitarget.h" "$W/inc/"
cat > "$W/inc/fficonfig.h" <<'EOC'
#define EH_FRAME_FLAGS "aw"
#define FFI_EXEC_TRAMPOLINE_TABLE 1
#define HAVE_INTTYPES_H 1
#define HAVE_MEMCPY 1
#define HAVE_MMAP 1
#define HAVE_MMAP_ANON 1
#define HAVE_MMAP_FILE 1
#define HAVE_MMAP_DEV_ZERO 0
#define HAVE_STDINT_H 1
#define HAVE_STDLIB_H 1
#define HAVE_STRING_H 1
#define HAVE_SYS_MMAN_H 1
#define HAVE_SYS_STAT_H 1
#define HAVE_SYS_TYPES_H 1
#define HAVE_UNISTD_H 1
#define HAVE_ALLOCA_H 1
#define STDC_HEADERS 1
#define SYMBOL_UNDERSCORE 1
#define VERSION "3.4.4"
#ifdef __ASSEMBLER__
#define FFI_HIDDEN(name) .private_extern name
#else
#define FFI_HIDDEN __attribute__((visibility("hidden")))
#endif
EOC

INC=(
  -I"$W/inc"
  -I"$F/darwin_common/include"
  -I"$F/darwin_ios/src/aarch64"
  -I"$F/include"
  -I"$JNI_INCLUDE"
  -I"$JNI_INCLUDE/darwin"
  -I"$HDR"
)
COMMON=(-O2 -fPIC -fvisibility=hidden -DFFI_STATIC_BUILD -D_REENTRANT)

for f in prep_cif types raw_api java_raw_api closures tramp debug; do
  "${CC[@]}" "${COMMON[@]}" "${INC[@]}" -w -c "$F/darwin_common/src/$f.c" -o "$W/obj/$f.o"
done
"${CC[@]}" "${COMMON[@]}" "${INC[@]}" -w -c "$F/darwin_ios/src/aarch64/ffi_arm64.c" -o "$W/obj/ffi_arm64.o"
"${CC[@]}" "${COMMON[@]}" "${INC[@]}" -c "$F/darwin_ios/src/aarch64/sysv_arm64.S" -o "$W/obj/sysv_arm64.o"

JNA_DEFS=(
  -DJNA_JNI_VERSION="\"$JNI_VERSION\""
  -DCHECKSUM="\"$md5\""
  -DNO_JAWT
  -DNO_WEAK_GLOBALS
  -DFFI_MMAP_EXEC_WRIT
  -DHAVE_PROTECTION
  -DTARGET_RT_MAC_CFM=0
)
for f in dispatch callback; do
  "${CC[@]}" "${COMMON[@]}" "${INC[@]}" "${JNA_DEFS[@]}" -x objective-c -w -c "$N/$f.c" -o "$W/obj/$f.o"
done

"${CC[@]}" -dynamiclib -install_name @rpath/libjnidispatch.dylib \
  -compatibility_version "$major.0.0" -current_version "$JNI_VERSION" \
  -framework Foundation -o "$W/libjnidispatch.dylib" "$W"/obj/*.o

# Verify platform is IOS and JNA JNI symbols are exported
if ! vtool -show-build "$W/libjnidispatch.dylib" | grep -q 'platform IOS'; then
  echo "[jnidispatch] ERROR: output is not platform IOS" >&2
  vtool -show-build "$W/libjnidispatch.dylib" >&2
  exit 1
fi
if ! nm -gU "$W/libjnidispatch.dylib" | grep -q 'Java_com_sun_jna_Native_getNativeVersion'; then
  echo "[jnidispatch] ERROR: missing Java_com_sun_jna_Native_getNativeVersion export" >&2
  exit 1
fi

cp "$W/libjnidispatch.dylib" "$OUT"
echo "[jnidispatch] built $OUT (JNA $JNA_TAG / native $JNI_VERSION)"
