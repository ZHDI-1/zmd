"""Isolated optional MathText renderer. Input is data, never a TeX program."""
import os
import resource
import signal
import sys

signal.alarm(5)
resource.setrlimit(resource.RLIMIT_CPU, (4, 4))
if sys.platform.startswith("linux"):
    resource.setrlimit(resource.RLIMIT_AS, (768 << 20, 768 << 20))

os.environ.update(OPENBLAS_NUM_THREADS="1", OMP_NUM_THREADS="1", MKL_NUM_THREADS="1")
import matplotlib as mpl
from matplotlib.font_manager import FontProperties
from matplotlib.mathtext import MathTextParser
from PIL import Image

# Use the internal parser directly. Never go through a backend with usetex.
mpl.rcParams.update({"text.usetex": False, "mathtext.fontset": "stix"})
source = sys.stdin.buffer.read(4097).decode("utf-8")
if len(source) > 4096 or "$" in source:
    sys.exit(1)
result = MathTextParser("agg").parse(
    "$" + " ".join(source.splitlines()) + "$", dpi=180, prop=FontProperties(size=22)
)
mask = Image.fromarray(result.image)
if mask.width > 4096 or mask.height > 2048 or mask.width * mask.height > 2_000_000:
    sys.exit(1)
image = Image.new("RGBA", mask.size, sys.argv[1])
image.putalpha(mask)
image.save(sys.stdout.buffer, format="PNG")
