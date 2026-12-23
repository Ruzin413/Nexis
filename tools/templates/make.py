"""Makes the presentations of all recipes, or of those named.

  python tools/templates/make.py <folder> [name ...] [--sets] [--check]

--sets makes one for each set of colors; --check only tries whether it works.
"""

import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from recipe import load  # noqa: E402

RECIPES = Path(__file__).resolve().parents[2] / "crates/slides/src/template/recipes"
folder, *names = [a for a in sys.argv[1:] if not a.startswith("--")]
Path(folder).mkdir(parents=True, exist_ok=True)
for path in sorted(RECIPES.glob("*.json")):
    if names and path.stem not in names:
        continue
    start = time.time()
    deck = load(path)
    for v in range(4 if "--sets" in sys.argv else 1):
        data = deck.write(v, template=False)
        name = path.stem + (f"-{v + 1}" if "--sets" in sys.argv else "")
        (Path(folder) / f"{name}.pptx").write_bytes(data)
    print(f"{path.stem}: {len(deck.slides)} slides, {len(data) // 1024} KB, {time.time() - start:.1f} s")
