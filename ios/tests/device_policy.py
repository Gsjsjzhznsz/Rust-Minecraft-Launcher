"""Reject hardware-specific iOS routing in tracked launcher sources."""
from pathlib import Path
import re
import subprocess

hardware = re.compile(
    r'\b(?:iPhone|iPad|iPod)\s*\d+\s*,\s*\d+\b|'
    r'\b(?:hw\.(?:machine|model)|SIMULATOR_MODEL_IDENTIFIER|modelIdentifier)\b|'
    r'["\'](?:Apple )?(?-i:A|M)\d{1,2}(?: Pro| Max| Ultra)?["\']', re.I)
ios_versions = re.compile(r'(?:@|#)available\s*\(\s*iOS\s+\d+\.\d+\.\d+|'
                          r'\b(?:systemVersion|operatingSystemVersionString)\s*(?:==|!=|compare:|isEqualToString:)')
sources = {'.m','.mm','.h','.hpp','.c','.cpp','.rs','.java','.swift','.ts','.js','.svelte','.kt','.py','.sh'}
errors=[]
for name in subprocess.check_output(['git','ls-files','-z']).decode().split('\0'):
    p=Path(name)
    if p.suffix not in sources or not p.is_file() or p.resolve()==Path(__file__).resolve():
        continue
    for i,line in enumerate(p.read_text(errors='replace').splitlines(),1):
        if hardware.search(line) or ios_versions.search(line):
            errors.append(f'{p}:{i}: review iOS device or patch version dependency')
if errors:
    raise SystemExit('\n'.join(errors))
