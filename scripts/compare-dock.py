#!/usr/bin/env python3
"""Compare actual source Window::grab PNGs to actual GPUI black/white renders.

Cutefish Toolkit 75e3245d window_compositing.cpp:621 (View::paintFlat)
does not apply view transforms. The exported -content.png is a flat grab,
not actual magnified artwork. Window::grab (window.cpp:685) invokes real
paintTree/layerMatrix and writes premultiplied BGRA, stored in PNG as raw
unpremultiplied Image bytes (image.cpp:27). Use its actual alpha and RGB
premultiplied channels directly; black RGB is raw, white is raw + (255-A).
Validate static flat-vs-window equivalence independently, never double
premultiply and never claim compositor glass pixels.

Geometry/state gates fail independently of glyph differences. Pixel metrics
are measured per actual rendered icon, never a screenshot of a mockup.
Compositor glass pixels are absent in both client-side inputs and unclaimed.
"""
import argparse
import csv
import json
from pathlib import Path
from PIL import Image, ImageChops, ImageStat

CASES = {
    "floating-bottom-light", "floating-bottom-dark", "docked-bottom-light", "docked-bottom-dark",
    "floating-left-light", "floating-right-dark", "docked-left-light", "docked-right-dark",
    "floating-bottom-opaque-light", "floating-bottom-opaque-dark",
    "floating-bottom-large", "floating-bottom-magnified",
}
SCALES = ("1", "1.5", "2")
ICONS = ("launchpad", "files", "terminal", "trash")

def read_tsv(path):
    with path.open() as f:
        return list(csv.DictReader(f, delimiter="\t"))

def rects(path):
    rows = read_tsv(path)
    assert len({r["component"] for r in rows}) == len(rows)
    return {r["component"]: {
        "logical": [float(r[k]) for k in ("x", "y", "width", "height")],
        "pixel": [int(r[k]) for k in ("pixel_x", "pixel_y", "pixel_width", "pixel_height")],
        "running": r["running"] == "1", "icon": r["icon"],
    } for r in rows}

def relative(r, origin):
    return [r[0]-origin[0], r[1]-origin[1], r[2], r[3]]

def screen(r, win):
    return [r[0]+win[0], r[1]+win[1], r[2], r[3]]

def delta(a, b):
    return [round(y-x,6) for x,y in zip(a,b)]

def max_abs(d):
    return max(abs(v) for v in d)

def crop_box(r, im):
    x,y,w,h=r
    return (max(0,x),max(0,y),min(im.width,x+w),min(im.height,y+h))

def on_backdrop(rgba, b):
    # Window::grab is premultiplied even though its PNG encoder marks it
    # unpremultiplied. Composite those actual bytes exactly.
    premul=rgba.convert("RGB")
    if b==0:
        return premul
    assert b==255
    complement=ImageChops.invert(rgba.getchannel("A"))
    return ImageChops.add(premul,Image.merge("RGB",(complement,)*3))

def verify_window_source(window,flat,transformed,prefix):
    assert window.size==flat.size
    wa=window.getchannel("A")
    # Premultiplied transparent content must have every color <= alpha.
    assert wa.getextrema()[0]==0 and wa.getextrema()[1]==255,prefix
    for channel in window.convert("RGB").split():
        assert ImageChops.subtract(channel,wa).getextrema()[1]==0,prefix
    if not transformed:
        assert ImageChops.difference(wa,flat.getchannel("A")).getextrema()==(0,0),prefix
        black=Image.alpha_composite(Image.new("RGBA",flat.size,(0,0,0,255)),flat).convert("RGB")
        assert ImageChops.difference(black,window.convert("RGB")).getbbox() is None,prefix

def centered(im, size, bg):
    canvas = Image.new("RGB",size,(bg,bg,bg))
    canvas.paste(im,((size[0]-im.width)//2,(size[1]-im.height)//2))
    return canvas

def rgb_metric(a,b):
    d=ImageChops.difference(a,b)
    channels=d.split()
    mean=sum(ImageStat.Stat(d).mean)/3
    max_ch=ImageChops.lighter(ImageChops.lighter(channels[0],channels[1]),channels[2])
    hist=max_ch.histogram()
    n=sum(hist)
    return {"mean_absolute_rgb":round(mean,4),"max_channel_error":max_ch.getextrema()[1],
            "pixels_with_max_error_le_8":round(sum(hist[:9])/n,6)}

def alpha_inferred(black,white):
    # Median of three per-channel black-vs-white differences. Retain the
    # direct composite comparisons too; numerical alpha is an estimate, not
    # an assertion GPUI returned an actual transparent RGBA buffer.
    values=bytes(255-sorted(max(0,min(255,w[i]-b[i])) for i in range(3))[1]
                 for b,w in zip(black.getdata(),white.getdata()))
    return Image.frombytes("L",black.size,values)

def support(a):
    return a.point(lambda v:255 if v>8 else 0)

def align_mask(im,size):
    canvas=Image.new("L",size,0)
    canvas.paste(im,((size[0]-im.width)//2,(size[1]-im.height)//2))
    return canvas

def count_on(mask):
    return mask.histogram()[255]

def iou(a,b):
    both=count_on(ImageChops.darker(a,b))
    either=count_on(ImageChops.lighter(a,b))
    return round(both/either,6) if either else None

def bbox_in(im):
    b=im.getbbox()
    return None if b is None else [b[0],b[1],b[2]-b[0],b[3]-b[1]]

def material(path):
    return {r["property"]:float(r["value"]) for r in read_tsv(path)}

parser=argparse.ArgumentParser()
parser.add_argument("original",type=Path,help="retained original evidence dir or captures dir")
parser.add_argument("native",type=Path,help="actual GPUI visual capture dir")
parser.add_argument("output",type=Path)
parser.add_argument("--require-pixel-parity",action="store_true",
                    help="also gate icon pixels; default reports differences without hiding them")
args=parser.parse_args()
orig=args.original/"captures" if (args.original/"captures").is_dir() else args.original
nativ=args.native
original_rows=read_tsv(orig/"cases.tsv"); native_rows=read_tsv(nativ/"cases.tsv")
wanted={(c,s) for c in CASES for s in SCALES}
assert len(original_rows)==len(native_rows)==len(wanted)==36
assert {(r["case"],r["scale"]) for r in original_rows}==wanted
assert {(r["case"],r["scale"]) for r in native_rows}==wanted
report={"comparison":"actual original C++ Window::grab transformed client pixels vs actual native GPUI strip black/white composites",
        "original_capture":"Window::grab paints real layer transforms, PNG raw premultiplied RGB + alpha; static checked against flat content",
        "flat_capture_limitation":"View::grab paintFlat does not apply view transforms, so it is not magnified icon evidence",
        "glass_pixels":"not compared; compositor-owned material declarations only",
        "geometry_tolerance_logical_px":1.0,"pixel_gate_enabled":args.require_pixel_parity,
        "cases":[],"geometry_failures":[],"pixel_differences":[],"material_differences":[]}
for case,scale_str in sorted(wanted):
    prefix=f"{case}@{scale_str}x"
    scale=float(scale_str)
    orc=rects(orig/f"{prefix}.regions.tsv")
    nrc=rects(nativ/f"{prefix}.regions.tsv")
    oc=Image.open(orig/f"{prefix}.png").convert("RGBA")
    flat=Image.open(orig/f"{prefix}-content.png").convert("RGBA")
    verify_window_source(oc,flat,case=="floating-bottom-magnified",prefix)
    nb=Image.open(nativ/f"{prefix}-black.png").convert("RGB")
    nw=Image.open(nativ/f"{prefix}-white.png").convert("RGB")
    assert nb.size==nw.size
    original_window=orc["window_screen"]["logical"]
    native_window=nrc["window_screen"]["logical"]
    original_panel=orc["panel_rest"]["logical"]
    native_panel=nrc["panel_rest"]["logical"]
    pg=delta(screen(original_panel,original_window),screen(native_panel,native_window))
    drawn=delta(relative(orc["panel_drawn"]["logical"],original_panel),
                relative(nrc["panel_drawn"]["logical"],native_panel))
    row={"case":case,"scale":scale,"original_dimensions":oc.size,"native_dimensions":nb.size,
         "panel_screen_delta":pg,"panel_drawn_relative_delta":drawn,"icons":{}}
    if max_abs(pg)>1.01 or max_abs(drawn)>1.01:
        report["geometry_failures"].append([prefix,"panel",pg,drawn])
    divdelta=delta(relative(orc["divider"]["logical"],original_panel),relative(nrc["divider"]["logical"],native_panel))
    row["divider_delta"]=divdelta
    if max_abs(divdelta)>1.01:
        report["geometry_failures"].append([prefix,"divider",divdelta])
    oa=oc.getchannel("A")
    na=alpha_inferred(nb,nw)
    for icon in ICONS:
        key=f"icon_{icon}"
        o,n=orc[key],nrc[key]
        d=delta(relative(o["logical"],original_panel),relative(n["logical"],native_panel))
        sd=delta(relative(orc[f"slot_{icon}"]["logical"],original_panel),
                 relative(nrc[f"slot_{icon}"]["logical"],native_panel))
        if max_abs(d)>1.01 or max_abs(sd)>1.01 or o["running"]!=n["running"]:
            report["geometry_failures"].append([prefix,key,d,sd,o["running"],n["running"]])
        obox,nbox=crop_box(o["pixel"],oc),crop_box(n["pixel"],nb)
        org=oc.crop(obox)
        nblack,nwhite=nb.crop(nbox),nw.crop(nbox)
        dims=(max(org.width,nblack.width),max(org.height,nblack.height))
        assert min(*dims)>0
        a=support(oa.crop(obox)); b=support(na.crop(nbox))
        ain,bin_=bbox_in(a),bbox_in(b)
        overlap=iou(align_mask(a,dims),align_mask(b,dims))
        assert ain and bin_ and overlap is not None, (prefix,icon,"missing actual ink")
        bm=rgb_metric(centered(on_backdrop(org,0),dims,0),centered(nblack,dims,0))
        wm=rgb_metric(centered(on_backdrop(org,255),dims,255),centered(nwhite,dims,255))
        pixel_pass=(bm["mean_absolute_rgb"]<=3 and wm["mean_absolute_rgb"]<=3
                    and bm["pixels_with_max_error_le_8"]>=0.95
                    and wm["pixels_with_max_error_le_8"]>=0.95 and overlap>=0.95)
        if not pixel_pass:
            report["pixel_differences"].append([prefix,icon,bm,wm,overlap])
        row["icons"][icon]={"geometry_delta":d,"slot_delta":sd,"asset_names":[o["icon"],n["icon"]],
                            "source_ink_bbox_inside_crop":ain,"native_ink_bbox_inside_crop":bin_,
                            "alpha_support_iou_estimate":overlap,"black_rgb":bm,"white_rgb":wm,
                            "pixel_gate":pixel_pass}
    # Compare actual native declared glass parameters only when provided.
    om=material(orig/f"{prefix}.material.tsv"); nm=material(nativ/f"{prefix}.material.tsv")
    common=sorted(set(om)&set(nm)); missing=sorted(set(om)-set(nm))
    mat_delta={key:round(nm[key]-om[key],6) for key in common}
    diffs={key:v for key,v in mat_delta.items() if abs(v)>(1 if key in ("corner_radius","background_blur_radius","edge_gap") else 1/256+0.001)}
    if diffs:
        report["material_differences"].append([prefix,diffs])
    row["material"]={"delta":mat_delta,"not_verified_in_native_fixture":missing}
    report["cases"].append(row)

assert len(report["cases"])==36
report["geometry_state_pass"]=not report["geometry_failures"]
report["pixel_gate_pass"]=not report["pixel_differences"]
report["material_declarations_pass"]=not report["material_differences"]
args.output.parent.mkdir(parents=True,exist_ok=True)
args.output.write_text(json.dumps(report,indent=2)+"\n")
print("Actual Dock comparison: 36 cases, 144 icon pairs;",
      f"geometry/state {'PASS' if report['geometry_state_pass'] else 'FAIL'} ({len(report['geometry_failures'])} differences);",
      f"icon pixel gate {'PASS' if report['pixel_gate_pass'] else 'DIFFERENCES'} ({len(report['pixel_differences'])}/144);",
      f"common material declarations {len(report['material_differences'])} differences; missing declarations explicitly reported; no glass pixels.")
if not report["geometry_state_pass"] or (args.require_pixel_parity and not report["pixel_gate_pass"]):
    raise SystemExit(1)
