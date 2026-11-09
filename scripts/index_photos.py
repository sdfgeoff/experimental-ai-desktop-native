"""Build a local JPEG gallery index and orientation-correct display copies."""
import argparse
import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
from PIL import Image, ImageOps

parser = argparse.ArgumentParser()
parser.add_argument('root', nargs='?', default=str(Path.home()))
parser.add_argument('--output', default='.local/photos')
args = parser.parse_args()
out = Path(args.output).resolve()
out.mkdir(parents=True, exist_ok=True)
paths = []
for base, dirs, files in os.walk(args.root):
    dirs[:] = [d for d in dirs if not d.startswith('.') and d not in
               ('node_modules', 'target', 'vendor', 'venv', 'go', 'Datasets')]
    paths.extend(Path(base) / f for f in files if f.lower().endswith(('.jpg', '.jpeg')))

def prepare(path):
    try:
        stat = path.stat()
        key = hashlib.sha256(f'{path}:{stat.st_mtime_ns}:{stat.st_size}'.encode()).hexdigest()[:24]
        preview = out / (key + '.jpg')
        with Image.open(path) as image:
            w, h = image.size
            if not preview.exists():
                image = ImageOps.exif_transpose(image)
                image.thumbnail((1600, 1200))
                image.convert('RGB').save(preview, quality=85)
        return dict(path=str(path), preview=str(preview), name=path.name,
                    folder=str(path.parent), width=w, height=h, modified=stat.st_mtime)
    except Exception as error:
        print(f'Skipped {path}: {error}')

with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
    photos = [p for p in pool.map(prepare, paths) if p]
photos.sort(key=lambda p: (-p['modified'], p['path']))
(out / 'index.json').write_text(json.dumps(photos))
print(f'Indexed {len(photos)} JPEGs in {len(set(p["folder"] for p in photos))} folders')
