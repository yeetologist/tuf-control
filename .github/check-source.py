import re
import subprocess
import tomllib
from pathlib import Path


errors = []
lengths = []


def check_manifest(path):
    manifest = tomllib.loads(path.read_text())
    if manifest.get('lints', {}).get('workspace') is not True:
        errors.append(f'{path}: missing workspace lint inheritance')


def check_rust(path, text):
    functions = {}
    for number, line in enumerate(text.splitlines(), 1):
        location = f'{path}:{number}'
        code = re.sub(r'"(?:\\.|[^"\\])*"', '""', line)
        if re.search(r'/\*|//(?! (?:SAFETY|INFALLIBLE): \S)', code):
            errors.append(f'{location}: code comment')
        if re.search(r'#!?\[\s*(?:allow|expect)\s*\(', code):
            errors.append(f'{location}: lint override')
        indent = len(line) - len(line.lstrip())
        start = re.match(r'\s*(?:pub(?:\([^)]*\))? )?(?:(?:async|const) )*fn (\w+)', line)
        if start and not line.endswith((';', '}')):
            functions[indent] = (number, start[1])
        if line.strip() == '}' and indent in functions:
            first, name = functions.pop(indent)
            size = number - first + 1
            lengths.append(size)
            if size >= 100:
                errors.append(f'{path}:{first}: {name} spans {size} lines')


for manifest in Path('crates').glob('*/Cargo.toml'):
    check_manifest(manifest)

files = subprocess.check_output(['git', 'ls-files', '-co', '--exclude-standard', '-z'])
for entry in files.decode().split('\0'):
    path = Path(entry)
    if not path.is_file():
        continue
    if path.suffix == '.rs':
        check_rust(path, path.read_text())
    elif path.suffix in {'.toml', '.nix', '.sh', '.yml', '.py'} or entry in {'run', 'install-launcher'}:
        for number, line in enumerate(path.read_text().splitlines(), 1):
            if re.match(r'\s*#(?!\!)', line):
                errors.append(f'{path}:{number}: code comment')

if errors:
    raise SystemExit('\n'.join(errors))
print(f'Longest Rust function: {max(lengths)} lines')
