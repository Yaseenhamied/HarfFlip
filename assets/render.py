"""Renders the SVG logos to PNG and builds the Windows icon. Needs Microsoft Edge and Pillow."""
import io, pathlib, struct, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor
from PIL import Image

HERE = pathlib.Path(__file__).resolve().parent
EDGE = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"

def shot(html, w, h, out):
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        page = pathlib.Path(tmp, "p.html"); page.write_text(html, encoding="utf-8")
        subprocess.run([EDGE, "--headless=new", "--disable-gpu", "--hide-scrollbars", f"--user-data-dir={tmp}/profile",
            "--default-background-color=00000000", f"--window-size={w},{h}", f"--screenshot={out}", page.as_uri()],
            check=True, capture_output=True, timeout=50)

def svg(name, size, out):
    code = (HERE / name).read_text(encoding="utf-8").replace("<svg ", f'<svg width="{size}" height="{size}" ', 1)
    shot(f"<body style='margin:0'>{code}", size, size, out)

def ico(images, out):
    blobs = []
    for im in images:
        b = io.BytesIO(); im.save(b, "PNG"); blobs.append(b.getvalue())
    head, off = struct.pack("<HHH", 0, 1, len(blobs)), 6 + 16 * len(blobs)
    for im, b in zip(images, blobs):
        head += struct.pack("<BBHHHHII"[:1] + "BBBBHHII", im.width % 256, im.height % 256, 0, 0, 1, 32, len(b), off); off += len(b)
    out.write_bytes(head + b"".join(blobs))

if __name__ == "__main__":
    small = pathlib.Path(tempfile.gettempdir(), "harfflip-small.png")
    jobs = [lambda: svg("logo.svg", 1024, HERE / "logo.png"), lambda: svg("logo-small.svg", 768, small)]
    banner = HERE / "banner.html"
    if banner.exists():
        jobs.append(lambda: shot(banner.read_text(encoding="utf-8").replace("{{LOGO}}", (HERE / "logo.svg").read_text(encoding="utf-8")), 1280, 640, HERE / "banner.png"))
    with ThreadPoolExecutor() as pool:
        [f.result() for f in [pool.submit(j) for j in jobs]]
    big = Image.open(HERE / "logo.png").convert("RGBA"); little = Image.open(small).convert("RGBA")
    ico([(little if n <= 32 else big).resize((n, n), Image.LANCZOS) for n in (16, 20, 24, 32, 48, 64, 128, 256)], HERE / "harfflip.ico")
