#!/usr/bin/env python3
"""Makes a film as .vav, H.264, H.265 and AV1 at the same size, and measures how close each is to the original.

python3 tests/score.py video.mp4 [--quality good] [--height 480] [--seconds 10] [--from 0]

Needs FFmpeg with libx264, libx265 and libsvtav1, and cargo build --release first.
VMAF is measured too if your FFmpeg has it. Higher is better for every number."""
import argparse, json, pathlib, re, subprocess, sys, tempfile, time

app = pathlib.Path(__file__).resolve().parent.parent / "target/release/vundu-aav"
p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
p.add_argument("video"); p.add_argument("--quality", default="good"); p.add_argument("--height", type=int, default=480)
p.add_argument("--seconds", type=float, default=10); p.add_argument("--from", dest="start", type=float, default=0); p.add_argument("--effort", default="1")
a = p.parse_args()

def ff(*w): return subprocess.run(["ffmpeg", "-nostdin", "-hide_banner", "-y", *map(str, w)], capture_output=True, text=True, check=True).stderr

with tempfile.TemporaryDirectory() as t:
    t = pathlib.Path(t); src = t / "src.mkv"
    ff("-ss", a.start, "-t", a.seconds, "-i", a.video, "-an", "-sn", "-vf", f"scale=-2:'min({a.height},ih)':flags=lanczos:out_color_matrix=bt709:out_range=tv,format=yuv420p", "-colorspace", "bt709", "-color_range", "tv", "-c:v", "ffv1", src)
    began = time.time()
    subprocess.run([app, "encode", src, t / "x.vav", "--quality", a.quality, "--effort", a.effort], check=True, stderr=subprocess.DEVNULL)
    took = {".vav": time.time() - began}
    subprocess.run([app, "decode", t / "x.vav", t / "vav.y4m"], check=True, stdout=subprocess.DEVNULL)
    size = (t / "x.vav").stat().st_size
    seconds = float(subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", src], capture_output=True, text=True).stdout)
    has_vmaf = " libvmaf " in subprocess.run(["ffmpeg", "-hide_banner", "-filters"], capture_output=True, text=True).stdout
    results = [(".vav", size, t / "vav.y4m")]
    kinds = {"H.264 (x264, slow)": ("libx264", "h264", ["-preset", "slow"]), "H.265 (x265, slow)": ("libx265", "hevc", ["-preset", "slow"]), "AV1 (SVT-AV1, 6)": ("libsvtav1", "ivf", ["-preset", "6"])}
    for name, (codec, kind, more) in kinds.items():
        # Look for the setting whose size is nearest to the .vav's, so quality can be compared fairly.
        low, high, best = 1, 51 if "264" in name or "265" in name else 63, None
        while low <= high:
            crf = (low + high) // 2; out = t / f"{codec}{crf}.{kind}"; began = time.time()
            try: ff("-i", src, "-c:v", codec, *more, "-crf", crf, "-pix_fmt", "yuv420p", out)
            except subprocess.CalledProcessError: print(f"Your FFmpeg cannot make {name}, so it is left out."); break
            n = out.stat().st_size
            if best is None or abs(n - size) < abs(best[1] - size): best = (name, n, out); took[name] = time.time() - began
            if n > size: low = crf + 1
            else: high = crf - 1
        if best: results.append(best)
    print(f"\n{a.video}, {a.seconds:g} seconds\n\n| Format | Size | Bitrate | PSNR | SSIM |" + (" VMAF |" if has_vmaf else "") + " Time |\n| --- | --- | --- | --- | --- |" + (" --- |" if has_vmaf else "") + " --- |")
    for name, n, f in results:
        s = ff("-i", f, "-i", src, "-lavfi", "[0:v]settb=AVTB,setpts=N[a];[1:v]settb=AVTB,setpts=N,split[b][c];[a]split[d][e];[d][b]psnr;[e][c]ssim", "-f", "null", "-")
        psnr, ssim = re.search(r"PSNR y:([\d.]+|inf)", s)[1], re.search(r"SSIM Y:([\d.]+)", s)[1]
        vmaf = ""
        if has_vmaf:
            v = ff("-i", f, "-i", src, "-lavfi", "[0:v]settb=AVTB,setpts=N[a];[1:v]settb=AVTB,setpts=N[b];[a][b]libvmaf", "-f", "null", "-")
            vmaf = f" {float(re.search(r'VMAF score: ([\d.]+)', v)[1]):.1f} |"
        print(f"| {name} | {n / 1000:.0f} KB | {n * 8 / seconds / 1000:.0f} kbps | {float(psnr):.2f} | {float(ssim):.4f} |{vmaf} {took[name]:.0f} s |")
