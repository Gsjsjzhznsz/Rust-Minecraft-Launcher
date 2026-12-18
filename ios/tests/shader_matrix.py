"""Offline regression: python3 ios/tests/shader_matrix.py /path/to/vanilla-1.20.1.jar"""
import json, os, re, subprocess, sys, tempfile, zipfile

root = 'assets/minecraft/shaders/'
data = bytearray()
with zipfile.ZipFile(sys.argv[1]) as jar:
    def include(match):
        text = jar.read(root + 'include/' + match[1].decode())
        return text.replace(b'#version 150', b'')
    for path in sorted(jar.namelist()):
        if not path.startswith((root+'core/',root+'program/')) or not path.endswith('.json'):
            continue
        spec = json.loads(jar.read(path))
        data.extend(path.encode()+b'\n')
        for stage, ext in [('vertex','.vsh'),('fragment','.fsh')]:
            code = jar.read(path.rsplit('/',1)[0]+'/'+spec[stage]+ext)
            code = re.sub(rb'#moj_import <([^>]+)>',include,code)
            data.extend(str(len(code)).encode()+b'\n'+code+b'\n')
with tempfile.TemporaryDirectory() as tmp:
    exe = tmp + '/matrix'
    subprocess.run(['cc','-Wall','-Werror','-Iapps/shell-tauri/src-tauri/gen/apple/Sources/QuartzIosBridge',
                    'ios/tests/shader_matrix.c','-l:libEGL.so.1','-ldl','-o',exe],check=True)
    subprocess.run([exe,"330"], check=True, env=dict(os.environ,EGL_PLATFORM="surfaceless",
                   LIBGL_ALWAYS_SOFTWARE="1",QUARTZ_TEST_CLOUD="1"))
    for dialect in ('330','150'):
        subprocess.run([exe,dialect],input=data,check=True,
                       env=dict(os.environ,EGL_PLATFORM='surfaceless',LIBGL_ALWAYS_SOFTWARE='1'))
