#!/usr/bin/env python3
"""Generate the RBeaver design file for FigCraft.

Reads the theme tokens from docs/VISION.md (the same table the Rust theme is built from),
writes a FigCraft command script and runs it headless with `figcraft-cli`, producing
~/Documents/rbeaver-design/RBeaver.figcraft plus one PNG render per page.

Every colour in the file is a variable in the "RBeaver" collection with a mode per theme
(Light / Dark — DBeaver's two themes — and our own Sand / Ember / Midnight / Forest). A frame's mode switches its whole subtree, so the same screen
is drawn once per theme simply by setting the mode on its top frame.

Usage:  python3 design/figcraft/build_design.py [--no-run]
FigCraft runs as a flatpak with access to ~/Documents only, so all I/O happens there.
"""
from __future__ import annotations

import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
VISION = ROOT / "docs" / "VISION.md"
OUT_DIR = Path.home() / "Documents" / "rbeaver-design"
COLL = "RBeaver"
MODES = ["Light", "Dark"]  # DBeaver's: every screen is drawn in both
OWN_MODES = ["Sand", "Ember", "Midnight", "Forest"]  # ours: same screens, other colours
ALL_MODES = MODES + OWN_MODES
FLATPAK = ["flatpak", "run", "--command=figcraft-cli", "ai.storyteller.figcraft"]

SANS = "Noto Sans"
MONO = "Noto Sans Mono"
W_REG, W_MED, W_SEMI, W_BOLD = "Regular", "Regular", "Bold", "Bold"


# ----------------------------------------------------------------------------- tokens
def read_tokens() -> dict[str, dict[str, str]]:
    """Token table: | Token | Key | <theme> … | Source |  (theme columns = between Key and Source)."""
    text = VISION.read_text()
    block = text.split("<!-- tokens:begin -->")[1].split("<!-- tokens:end -->")[0]
    lines = block.strip().splitlines()
    split = lambda line: [c.strip().strip("`") for c in line.strip().strip("|").split("|")]
    header = split(lines[0])
    modes = []
    for h in header[2:]:
        if h.startswith("Source"):
            break
        modes.append(h.split()[0])
    assert modes == ALL_MODES, f"token columns {modes} != {ALL_MODES}"
    tokens: dict[str, dict[str, str]] = {}
    for line in lines[2:]:
        cells = split(line)
        tokens[cells[1]] = {m: cells[2 + i] for i, m in enumerate(modes)}
    return tokens


# ----------------------------------------------------------------------------- builder
class B:
    def __init__(self) -> None:
        self.cmds: list[dict] = []
        self.n = 0

    def _ref(self) -> str:
        self.n += 1
        return f"n{self.n}"

    def cmd(self, command: str, params: dict, ref: str | None = None) -> str | None:
        c = {"command": command, "params": params}
        if ref:
            c["as"] = ref
        self.cmds.append(c)
        return ref

    @staticmethod
    def paint(v):
        if v is None:
            return "none"
        if isinstance(v, str) and v.startswith("#"):
            return v
        return {"$var": v}

    def frame(self, parent, name, w=None, h=None, x=None, y=None, fill=None, stroke=None,
              sides=None, layout=None, pad=None, gap=None, sh=None, sv=None, radius=None,
              main=None, cross=None, clip=True, absolute=False, wrap=False):
        ref = self._ref()
        props: dict = {"fill": self.paint(fill), "clip": clip}
        if layout:
            props["layout"] = layout
        if pad is not None:
            props["padding"] = pad
        if gap is not None:
            props["gap"] = gap
        if main:
            props["mainAlign"] = main
        if cross:
            props["crossAlign"] = cross
        if wrap:
            props["wrap"] = True
        if stroke:
            props["stroke"] = self.paint(stroke)
            props["strokeAlign"] = "inside"
            if sides:  # "trbl" subset
                for s, k in zip("trbl", ["Top", "Right", "Bottom", "Left"]):
                    props[f"stroke{k}Weight"] = 1 if s in sides else 0
            else:
                props["strokeWeight"] = 1
        if layout and w is None and not sh:
            sh = "hug"
        if layout and h is None and not sv:
            sv = "hug"
        if sh:
            props["sizingH"] = sh
        if sv:
            props["sizingV"] = sv
        if absolute:
            props["absolute"] = True
        p = {"type": "frame", "name": name, "select": False, "props": props}
        if w is not None:
            p["width"] = w
        if h is not None:
            p["height"] = h
        if x is not None:
            p["x"] = x
        if y is not None:
            p["y"] = y
        if parent:
            p["parent"] = {"$ref": parent}
        self.cmd("node.create", p, ref)
        if radius == "r":  # theme radius: 4 / 4 / 0
            self.cmd("variable.bind", {"ids": [{"$ref": ref}], "field": "cornerRadius", "variable": "radius"})
        elif radius:
            self.cmd("node.set", {"ids": [{"$ref": ref}], "props": {"cornerRadius": radius}})
        return ref

    def text(self, parent, s, size=12, weight=W_REG, color="text", mono=False, italic=False,
             name=None, w=None, sh=None, align=None, x=None, y=None, upper=False, spacing=None):
        ref = self._ref()
        family = MONO if mono else SANS
        style = weight
        if mono and italic:
            style = "Italic"
        props = {"fontFamily": family, "fontStyle": style, "fontSize": size, "fill": self.paint(color)}
        if italic and not mono:
            props["fontStyle"] = "Italic" if weight == W_REG else f"{weight} Italic"
        if w is not None:
            props["textAutoResize"] = "height"
        if sh:
            props["sizingH"] = sh
        if align:
            props["textAlign"] = align
        if upper:
            props["textCase"] = "upper"
        if spacing is not None:
            props["letterSpacing"] = spacing
        p = {"type": "text", "text": s, "select": False, "props": props}
        if name:
            p["name"] = name
        if w is not None:
            p["width"] = w
        if x is not None:
            p["x"] = x
        if y is not None:
            p["y"] = y
        if parent:
            p["parent"] = {"$ref": parent}
        self.cmd("node.create", p, ref)
        return ref

    def rect(self, parent, w, h, fill, x=None, y=None, name="rect", radius=None, sh=None, sv=None):
        ref = self._ref()
        props = {"fill": self.paint(fill)}
        if radius is not None:
            props["cornerRadius"] = radius
        if sh:
            props["sizingH"] = sh
        if sv:
            props["sizingV"] = sv
        p = {"type": "rectangle", "name": name, "width": w, "height": h, "select": False, "props": props}
        if x is not None:
            p["x"] = x
        if y is not None:
            p["y"] = y
        if parent:
            p["parent"] = {"$ref": parent}
        self.cmd("node.create", p, ref)
        return ref

    def ellipse(self, parent, d, fill, x=None, y=None, name="dot"):
        ref = self._ref()
        p = {"type": "ellipse", "name": name, "width": d, "height": d, "select": False,
             "props": {"fill": self.paint(fill)}, "parent": {"$ref": parent}}
        if x is not None:
            p["x"], p["y"] = x, y
        self.cmd("node.create", p, ref)
        return ref

    def icon(self, parent, name, color="icon", size=16, filled=False):
        box = self.frame(parent, f"icon/{name}", w=size, h=size, clip=False)
        path = ICONS[name]
        props = {"strokeWeight": 1.4, "strokeCap": "round", "strokeJoin": "round"}
        if filled:
            props.update({"fill": self.paint(color), "stroke": "none"})
        else:
            props.update({"fill": "none", "stroke": self.paint(color)})
        p = {"type": "vector", "name": name, "path": path, "x": 0, "y": 0, "select": False,
             "parent": {"$ref": box}, "props": props}
        self.cmd("node.create", p)
        return box

    def set_mode(self, ref, mode):
        self.cmd("variable.setMode", {"ids": [{"$ref": ref}], "collection": COLL, "mode": mode})

    def line(self, parent, w=None, h=None, color="border", sh=None, sv=None):
        return self.rect(parent, w or 1, h or 1, color, name="divider", sh=sh, sv=sv)


ICONS = {
    "play": "M5 3 L13 8 L5 13 Z",
    "script": "M2 3 H8 M2 6.5 H6 M2 10 H6 M9 5.5 L14 9 L9 12.5 Z",
    "plan": "M2 13.5 H14 M4.5 13.5 V8 M8 13.5 V3.5 M11.5 13.5 V10",
    "stop": "M4 4 H12 V12 H4 Z",
    "plus": "M8 3 V13 M3 8 H13",
    "refresh": "M13 8 A5 5 0 1 1 11.5 4.5 M13 2.5 V5.5 H10",
    "minus": "M3 8 H13",
    "collapse": "M3 4.5 H13 M3 8 H13 M3 11.5 H13",
    "search": "M7 2.5 A4.5 4.5 0 1 1 6.99 2.5 Z M10.5 10.5 L14 14",
    "chev_r": "M6 4 L10 8 L6 12",
    "chev_d": "M4 6 L8 10 L12 6",
    "table": "M2 3 H14 V13 H2 Z M2 6.5 H14 M6.5 6.5 V13",
    "view": "M1.5 8 C3.5 4.5 5.5 3.5 8 3.5 C10.5 3.5 12.5 4.5 14.5 8 C12.5 11.5 10.5 12.5 8 12.5 C5.5 12.5 3.5 11.5 1.5 8 Z M8 6 A2 2 0 1 1 7.99 6 Z",
    "folder": "M2 4 H6 L7.5 5.5 H14 V12.5 H2 Z",
    "function": "M11 2.5 H9.5 C8.5 2.5 8 3 8 4 V12 C8 13 7.5 13.5 6.5 13.5 H5 M5.5 7 H10.5",
    "database": "M3 4 C3 2.9 5.2 2.2 8 2.2 C10.8 2.2 13 2.9 13 4 V12 C13 13.1 10.8 13.8 8 13.8 C5.2 13.8 3 13.1 3 12 Z M3 4 C3 5.1 5.2 5.8 8 5.8 C10.8 5.8 13 5.1 13 4",
    "schema": "M2.5 2.5 H7 V7 H2.5 Z M9 9 H13.5 V13.5 H9 Z M4.75 7 V11.25 H9",
    "save": "M3 2.5 H11 L13.5 5 V13.5 H3 Z M5.5 2.5 V6 H10 V2.5 M5.5 13.5 V9.5 H10.5 V13.5",
    "trash": "M3 4.5 H13 M6 4.5 V2.5 H10 V4.5 M4.5 4.5 L5.2 13.5 H10.8 L11.5 4.5",
    "filter": "M2 3 H14 L9.5 8.5 V13 L6.5 11.5 V8.5 Z",
    "sort": "M5 3 V13 M2.5 10.5 L5 13 L7.5 10.5 M11 13 V3 M8.5 5.5 L11 3 L13.5 5.5",
    "check": "M3 8.5 L6.5 12 L13 4.5",
    "undo": "M5.5 3.5 L2.5 6.5 L5.5 9.5 M2.5 6.5 H10 A3.5 3.5 0 0 1 10 13.5 H6.5",
    "close": "M4 4 L12 12 M12 4 L4 12",
    "key": "M5.5 6.5 A3 3 0 1 1 5.49 6.5 Z M8.3 8.3 L14 14 M11.5 11.5 L13 10 M12.8 12.8 L14.3 11.3",
    "index": "M3 3.5 H13 M3 6.5 H10 M3 9.5 H13 M3 12.5 H8",
    "gear": "M8 5.5 A2.5 2.5 0 1 1 7.99 5.5 Z M8 1.5 V3.5 M8 12.5 V14.5 M1.5 8 H3.5 M12.5 8 H14.5 M3.4 3.4 L4.8 4.8 M11.2 11.2 L12.6 12.6 M3.4 12.6 L4.8 11.2 M11.2 4.8 L12.6 3.4",
    "lock": "M3.5 7.5 H12.5 V14 H3.5 Z M5.5 7.5 V5 A2.5 2.5 0 0 1 10.5 5 V7.5",
    "link": "M6.5 9.5 L9.5 6.5 M7 4.5 L8.5 3 A2.8 2.8 0 0 1 13 7.5 L11.5 9 M9 11.5 L7.5 13 A2.8 2.8 0 0 1 3 8.5 L4.5 7",
    "file": "M4 2 H9.5 L12.5 5 V14 H4 Z M9.5 2 V5 H12.5",
    "terminal": "M2 3 H14 V13 H2 Z M4.5 6 L6.5 8 L4.5 10 M8 10.5 H11",
    "history": "M8 2.5 A5.5 5.5 0 1 1 2.6 6.8 M2.5 2.5 V6.5 H6.5 M8 5 V8.5 L10.5 10",
    "download": "M8 2.5 V10 M5 7.5 L8 10.5 L11 7.5 M3 13.5 H13",
    "dots": "M3.5 8 H3.6 M8 8 H8.1 M12.5 8 H12.6",
}

# engine badge: (abbr, token)
ENGINES = {"pg": ("Pg", "engine_pg"), "my": ("My", "engine_mysql"),
           "sl": ("Sl", "engine_sqlite"), "ch": ("Ch", "engine_ch"), "or": ("Or", "engine_oracle")}


def engine_badge(b: B, parent, kind, size=16):
    abbr, tok = ENGINES[kind]
    f = b.frame(parent, f"engine/{abbr}", w=size, h=size, fill=tok, layout="horizontal",
                main="center", cross="center", radius=3)
    b.text(f, abbr, size=8 if size <= 16 else 13, weight=W_BOLD,
           color="engine_ch_fg" if kind == "ch" else "engine_fg")
    return f


# ----------------------------------------------------------------------------- shared chrome
MENUS = ["File", "Edit", "Navigate", "Search", "SQL Editor", "Database", "Window", "Help"]


def title_bar(b: B, root, title):
    t = b.frame(root, "Title bar", h=28, sh="fill", fill="panel", stroke="border", sides="b",
                layout="horizontal", pad=[0, 12, 0, 12], gap=8, cross="center")
    app = b.frame(t, "app icon", w=14, h=14, fill="accent", radius=3)
    b.text(t, title, size=12, weight=W_MED, color="text_secondary", sh="fill", align="center")
    for _ in range(3):
        b.ellipse(t, 10, "border")
    return t


def menu_bar(b: B, root):
    m = b.frame(root, "Menu bar", h=26, sh="fill", fill="menu_bg", stroke="border", sides="b",
                layout="horizontal", pad=[0, 6, 0, 6], gap=2, cross="center")
    for name in MENUS:
        item = b.frame(m, f"menu/{name}", layout="horizontal", pad=[3, 8, 3, 8], sh="hug", sv="hug", radius="r")
        b.text(item, name, size=13, color="text")
    return m


def tool_button(b: B, parent, icon, color="icon", label=None, filled=False):
    btn = b.frame(parent, f"btn/{icon}", h=28, layout="horizontal", pad=[0, 7, 0, 7], gap=6,
                  cross="center", sh="hug", radius="r")
    b.icon(btn, icon, color=color, filled=filled)
    if label:
        b.text(btn, label, size=11, color="text_muted")
    return btn


def separator(b: B, parent, h=22):
    b.rect(parent, 1, h, "border", name="separator")


def toolbar(b: B, root, manual=True, pending=1):
    tb = b.frame(root, "Toolbar", h=40, sh="fill", fill="toolbar_bg", stroke="border", sides="b",
                 layout="horizontal", pad=[0, 10, 0, 10], gap=8, cross="center")
    conn = b.frame(tb, "Active connection", w=196, h=28, fill="input_bg", stroke="border", radius="r",
                   layout="horizontal", pad=[0, 8, 0, 8], gap=8, cross="center")
    engine_badge(b, conn, "pg")
    b.text(conn, "prod-postgres", size=12, weight=W_MED, sh="fill")
    b.ellipse(conn, 6, "success")
    b.icon(conn, "chev_d", size=16)
    db = b.frame(tb, "Active database / schema", w=168, h=28, fill="input_bg", stroke="border", radius="r",
                 layout="horizontal", pad=[0, 8, 0, 8], gap=6, cross="center")
    b.icon(db, "schema", color="icon_table")
    b.text(db, "shop · public", size=12, sh="fill")
    b.icon(db, "chev_d")
    separator(b, tb)
    seg = b.frame(tb, "Transaction mode", h=28, fill="input_bg", stroke="border", radius="r",
                  layout="horizontal", pad=1, gap=0, cross="center", sh="hug")
    for label, on in (("Auto", not manual), ("Manual", manual)):
        s = b.frame(seg, f"tx/{label}", h=26, fill="accent" if on else None, layout="horizontal",
                    pad=[0, 10, 0, 10], cross="center", sh="hug", radius="r")
        b.text(s, label, size=12, weight=W_SEMI if on else W_REG, color="on_accent" if on else "text_secondary")
    tool_button(b, tb, "check", color="success")
    tool_button(b, tb, "undo", color="danger")
    if pending:
        chip = b.frame(tb, "pending tx", h=20, fill="pending", radius=10, layout="horizontal",
                       pad=[0, 8, 0, 8], cross="center", sh="hug")
        b.text(chip, f"{pending} pending", size=11, weight=W_SEMI, color="warning")
    separator(b, tb)
    tool_button(b, tb, "file")
    tool_button(b, tb, "play", color="success", label="Ctrl+Enter", filled=True)
    tool_button(b, tb, "script", color="success")
    tool_button(b, tb, "plan")
    tool_button(b, tb, "stop", color="text_muted")
    spacer = b.frame(tb, "spacer", h=1, sh="fill")
    search = b.frame(tb, "Search objects", w=280, h=28, fill="input_bg", stroke="border", radius="r",
                     layout="horizontal", pad=[0, 8, 0, 8], gap=8, cross="center")
    b.icon(search, "search", color="text_muted")
    b.text(search, "Search objects", size=12, color="text_muted", sh="fill")
    b.text(search, "Ctrl+Shift+F", size=11, color="text_muted", mono=True)
    return tb


def status_bar(b: B, root, items_right=("Ln 14, Col 55", "UTF-8", "LF", "SQL", "RBeaver 0.1.0"),
               left=("prod-postgres", "shop.public", "Manual commit · 1 pending")):
    s = b.frame(root, "Status bar", h=24, sh="fill", fill="status_bg", stroke="border", sides="t",
                layout="horizontal", pad=[0, 10, 0, 10], gap=14, cross="center")
    b.ellipse(s, 7, "success")
    for i, t in enumerate(left):
        b.text(s, t, size=11, color="warning" if "pending" in t else "status_text",
               weight=W_MED if i == 0 else W_REG)
    b.frame(s, "spacer", h=1, sh="fill")
    for t in items_right:
        b.text(s, t, size=11, color="status_text")
    return s


def panel_header(b: B, parent, title, icons=("plus", "refresh", "collapse"), h=30):
    hd = b.frame(parent, f"{title} header", h=h, sh="fill", fill="panel", stroke="border", sides="b",
                 layout="horizontal", pad=[0, 6, 0, 10], gap=2, cross="center")
    b.text(hd, title, size=12, weight=W_SEMI, sh="fill")
    for ic in icons:
        bt = b.frame(hd, f"btn/{ic}", w=22, h=22, layout="horizontal", main="center", cross="center", radius="r")
        b.icon(bt, ic)
    return hd


# --- navigator ---------------------------------------------------------------------------
NAV = [
    ("pg", "prod-postgres", 0, "open", "10.0.4.12:5432"),
    ("folder", "Databases", 1, "open", "3"),
    ("db", "shop", 2, "open", ""),
    ("folder", "Schemas", 3, "open", "2"),
    ("schema", "public", 4, "open", ""),
    ("folder", "Tables", 5, "open", "12"),
    ("table", "addresses", 6, "closed", "18K"),
    ("table", "categories", 6, "closed", "64"),
    ("table", "coupons", 6, "closed", "1.2K"),
    ("table", "customers", 6, "closed", "48K"),
    ("table", "inventory", 6, "closed", "9.1K"),
    ("table", "order_items", 6, "closed", "2.4M"),
    ("table", "orders", 6, "closed", "612K", True),
    ("table", "payments", 6, "closed", "598K"),
    ("table", "products", 6, "closed", "9.1K"),
    ("table", "reviews", 6, "closed", "77K"),
    ("table", "shipments", 6, "closed", "540K"),
    ("table", "suppliers", 6, "closed", "212"),
    ("folder", "Views", 5, "open", "3"),
    ("view", "v_daily_revenue", 6, "closed", ""),
    ("view", "v_open_orders", 6, "closed", ""),
    ("view", "v_top_customers", 6, "closed", ""),
    ("folder", "Indexes", 5, "closed", "27"),
    ("folder", "Functions", 5, "open", "3"),
    ("fn", "fn_order_total(bigint)", 6, "none", ""),
    ("fn", "fn_restock()", 6, "none", ""),
    ("fn", "trg_set_updated_at()", 6, "none", ""),
    ("folder", "Sequences", 5, "closed", "6"),
    ("schema", "audit", 4, "closed", ""),
    ("db", "analytics", 2, "closed", ""),
    ("db", "postgres", 2, "closed", ""),
    ("folder", "Roles", 1, "closed", "8"),
    ("my", "analytics-mysql", 0, "closed", "MySQL 8.4"),
    ("sl", "local-dev.sqlite", 0, "closed", "~/dev/app.db"),
    ("ch", "events-clickhouse", 0, "closed", "ClickHouse 24.8"),
    ("pg", "staging-postgres", 0, "closed", "not connected"),
]
NAV_ICON = {"folder": ("folder", "icon_folder"), "db": ("database", "icon_table"),
            "schema": ("schema", "icon_index"), "table": ("table", "icon_table"),
            "view": ("view", "icon_view"), "fn": ("function", "icon_function")}


def navigator(b: B, parent, rows=NAV, selected="orders"):
    nav = b.frame(parent, "Database Navigator", w=300, sv="fill", fill="panel", stroke="border", sides="r",
                  layout="vertical")
    panel_header(b, nav, "Database Navigator")
    fb = b.frame(nav, "filter", sh="fill", h=34, layout="horizontal", pad=[5, 8, 5, 8], cross="center")
    fi = b.frame(fb, "Filter navigator", sh="fill", h=24, fill="input_bg", stroke="border", radius="r",
                 layout="horizontal", pad=[0, 6, 0, 6], gap=6, cross="center")
    b.icon(fi, "filter", color="text_muted", size=16)
    b.text(fi, "Filter navigator", size=12, color="text_muted")
    tree = b.frame(nav, "tree", sh="fill", sv="fill", layout="vertical", pad=[2, 0, 2, 0])
    for r in rows:
        kind, label, depth, state, meta = r[:5]
        sel = label == selected
        row = b.frame(tree, f"row/{label}", h=24, sh="fill", fill="selection" if sel else None,
                      layout="horizontal", pad=[0, 8, 0, 6 + depth * 16], gap=4, cross="center")
        if sel:
            mk = b.rect(row, 2, 24, "focus", x=0, y=0, name="selected marker")
            fix_absolute(b, [mk])
        if state == "open":
            b.icon(row, "chev_d", color="text_muted")
        elif state == "closed":
            b.icon(row, "chev_r", color="text_muted")
        else:
            b.frame(row, "indent", w=16, h=16)
        if kind in ENGINES:
            engine_badge(b, row, kind)
        else:
            ic, col = NAV_ICON[kind]
            b.icon(row, ic, color=col)
        b.text(row, label, size=12.5, weight=W_SEMI if depth == 0 or sel else W_REG, sh="fill")
        if meta:
            b.text(row, meta, size=11, color="text_muted")
    return nav


def fix_absolute(b: B, refs):
    for r in refs:
        b.cmd("node.set", {"ids": [{"$ref": r}], "props": {"absolute": True}})


def tabs_strip(b: B, parent, tabs, h=32, name="tabs", fill="panel"):
    strip = b.frame(parent, name, h=h, sh="fill", fill=fill, stroke="border", sides="b",
                    layout="horizontal", pad=[0, 0, 0, 0], gap=0, cross="max")
    for t in tabs:
        label, active = t[0], t[1]
        icon = t[2] if len(t) > 2 else None
        meta = t[3] if len(t) > 3 else None
        dirty = t[4] if len(t) > 4 else False
        tab = b.frame(strip, f"tab/{label}", h=h, sh="hug", fill="editor_bg" if active else None,
                      layout="horizontal", pad=[0, 12, 0, 12], gap=6, cross="center")
        if active:  # 2 px focus bar on top, like DBeaver's active editor tab
            b.cmd("node.set", {"ids": [{"$ref": tab}], "props": {
                "stroke": {"$var": "focus"}, "strokeAlign": "inside", "strokeTopWeight": 2,
                "strokeRightWeight": 0, "strokeBottomWeight": 0, "strokeLeftWeight": 0}})
        inner = tab
        if icon:
            b.icon(inner, icon, color="accent" if icon == "file" else "icon_table")
        b.text(inner, label, size=12, weight=W_SEMI if active else W_REG,
               color="text" if active else "text_secondary")
        if meta:
            b.text(inner, meta, size=11, color="text_muted")
        if dirty:
            b.ellipse(inner, 7, "accent")
        if active:
            b.icon(inner, "close", color="text_muted", size=16)
    return strip


# --- sql editor ------------------------------------------------------------------------
SQL = [
    "-- Top customers by revenue, last 30 days",
    "SELECT o.customer_id,",
    "       c.email,",
    "       count(*)        AS orders,",
    "       sum(o.total)    AS revenue",
    "FROM   public.orders o",
    "JOIN   public.customers c ON c.id = o.customer_id",
    "WHERE  o.created_at >= now() - INTERVAL '30 days'",
    "  AND  o.status <> 'cancelled'",
    "GROUP  BY o.customer_id, c.email",
    "ORDER  BY revenue DESC",
    "LIMIT  200;",
    "",
    "SELECT * FROM public.orders o WHERE o.created_at >= '2026-11-01' ORDER BY o.id;",
    "",
]
KW = {"SELECT", "FROM", "JOIN", "ON", "WHERE", "AND", "OR", "GROUP", "BY", "ORDER", "LIMIT", "AS",
      "DESC", "ASC", "INTERVAL", "NOT", "IN", "IS", "NULL", "CREATE", "TABLE", "PRIMARY", "KEY",
      "REFERENCES", "DEFAULT", "CONSTRAINT", "INDEX", "UNIQUE", "ALTER", "ADD", "COLUMN", "UPDATE",
      "SET", "INSERT", "INTO", "VALUES", "DELETE", "BEGIN", "COMMIT", "USING", "CHECK"}
TOKRE = re.compile(r"('[^']*')|(\d+(?:\.\d+)?)|([A-Za-z_][A-Za-z0-9_]*)|(\s+)|([^\sA-Za-z0-9_']+)")


def tokenize(line):
    if line.strip().startswith("--"):
        return [(line, "syn_comment", True)]
    out = []
    for m in TOKRE.finditer(line):
        s = m.group(0)
        if m.group(1):
            out.append((s, "syn_string", False))
        elif m.group(2):
            out.append((s, "syn_number", False))
        elif m.group(3):
            nxt = line[m.end():m.end() + 1]
            if s.upper() in KW:
                out.append((s, "syn_keyword", "kw"))
            elif nxt == "(":
                out.append((s, "syn_function", False))
            else:
                out.append((s, "syn_ident", False))
        elif m.group(4):
            out.append((s, "syn_ident", False))
        else:
            out.append((s, "syn_operator", False))
    # merge whitespace into the following token to keep the node count down
    merged = []
    for t in out:
        if merged and t[0].isspace():
            merged.append(t)
        else:
            merged.append(t)
    return merged


def code_block(b: B, parent, lines, cur=None, start=1, name="SQL editor", sv="fill", sh="fill"):
    ed = b.frame(parent, name, sh=sh, sv=sv, fill="editor_bg", layout="vertical", pad=[6, 0, 6, 0])
    for i, src in enumerate(lines):
        is_cur = cur == i
        row = b.frame(ed, f"line {i + start}", h=20, sh="fill", fill="current_line" if is_cur else None,
                      layout="horizontal", gap=0, cross="center")
        gut = b.frame(row, "gutter", w=52, h=20, layout="horizontal", pad=[0, 14, 0, 0], main="max", cross="center")
        b.text(gut, str(i + start), size=12, color="text" if is_cur else "gutter", mono=True)
        if is_cur:
            b.rect(row, 2, 20, "accent", name="current marker")
        b.frame(row, "pad", w=10, h=20)
        for s, col, kw in tokenize(src):
            if s.isspace():
                b.text(row, s.replace(" ", " "), size=13, mono=True, color=col)
                continue
            b.text(row, s, size=13, mono=True, color=col, weight=W_BOLD if kw == "kw" else W_REG,
                   italic=kw is True)
        if is_cur:
            b.rect(row, 2, 17, "accent", name="caret")
    return ed


# --- data grid -------------------------------------------------------------------------
COLS = [("#", "", 44, "right"), ("id", "int8", 84, "right"), ("customer_id", "int8", 118, "right"),
        ("status", "varchar", 124, "left"), ("total", "numeric", 104, "right"),
        ("currency", "bpchar", 96, "left"), ("created_at", "timestamptz", 196, "left"),
        ("shipped_at", "timestamptz", 196, "left"), ("note", "text", 260, "left")]
DATA = [
    [10421, 3381, "shipped", "129.90", "USD", "2026-11-01 09:14:22", "2026-11-02 16:40:01", "Gift wrap"],
    [10422, 1207, "processing", "54.00", "EUR", "2026-11-01 09:31:07", None, None],
    [10423, 5590, "shipped", "312.45", "USD", "2026-11-01 10:02:51", "2026-11-03 08:12:40", None],
    [10424, 3381, "cancelled", "0.00", "USD", "2026-11-01 11:47:19", None, "Customer request"],
    [10425, 7712, "processing", "89.99", "GBP", "2026-11-01 12:05:33", None, "Leave at front desk"],
    [10426, 2048, "shipped", "1240.00", "USD", "2026-11-01 13:21:08", "2026-11-02 10:55:12", None],
    [10427, 6631, "refunded", "75.50", "EUR", "2026-11-01 14:38:44", "2026-11-02 09:01:27", "Damaged in transit"],
    [10428, 1207, "shipped", "18.20", "EUR", "2026-11-01 15:10:02", "2026-11-03 14:22:18", None],
    [10429, 9004, "pending", "230.00", "USD", "2026-11-01 16:44:56", None, None],
    [10430, 4412, "shipped", "64.75", "CAD", "2026-11-01 17:03:30", "2026-11-04 11:48:09", None],
    [10431, 5590, "processing", "149.00", "USD", "2026-11-01 18:29:15", None, "Split shipment"],
    [10432, 8120, "shipped", "42.10", "GBP", "2026-11-01 19:52:47", "2026-11-03 13:30:55", None],
    [10433, 3071, "shipped", "999.00", "USD", "2026-11-01 20:16:03", "2026-11-02 18:04:36", "Priority"],
    [10434, 6631, "pending", "12.99", "EUR", "2026-11-01 21:40:29", None, None],
    [10435, 2210, "shipped", "305.60", "USD", "2026-11-01 22:08:11", "2026-11-04 07:19:42", None],
    [10436, 7712, "delivered", "58.00", "GBP", "2026-11-01 23:55:38", "2026-11-02 12:44:03", None],
]


def data_grid(b: B, parent, cols=COLS, data=DATA, selected=4, pending=None, row_state=None,
              focus_cell=(4, 8), nrows=16, sv=None, h=None, name="Data grid"):
    """pending: set of (row, col) cells; row_state: {row: 'insert'|'delete'|'update'}."""
    pending = pending or set()
    row_state = row_state or {}
    g = b.frame(parent, name, sh="fill", sv=sv, h=h, fill="editor_bg", layout="vertical")
    hd = b.frame(g, "header", h=30, sh="fill", fill="grid_header", stroke="border", sides="b",
                 layout="horizontal", cross="center")
    for name_, typ, w, align in cols:
        c = b.frame(hd, f"col/{name_}", w=w, h=30, stroke="grid_line", sides="r", layout="horizontal",
                    pad=[0, 8, 0, 8], gap=5, cross="center", main="max" if align == "right" and not typ else None)
        if name_ != "#":
            if name_ == "id":
                b.icon(c, "key", color="accent", size=16)
            b.text(c, name_, size=12, weight=W_SEMI)
            b.text(c, typ, size=10.5, color="text_muted")
    b.frame(hd, "rest", h=30, sh="fill")
    for i, d in enumerate(data[:nrows]):
        st = row_state.get(i)
        sel = i == selected
        fill = "selection" if sel else ("grid_alt" if i % 2 else "editor_bg")
        r = b.frame(g, f"row {i + 1}", h=25, sh="fill", fill=fill, stroke="grid_line", sides="b",
                    layout="horizontal", cross="center")
        vals = [("+" if st == "insert" else str(i + 1))] + d
        for j, (v, (cn, typ, w, align)) in enumerate(zip(vals, cols)):
            is_null = v is None
            cell_fill = None
            if j == 0:
                cell_fill = {"insert": "success", "delete": "danger", "update": "pending"}.get(st, "grid_header")
            elif (i, j) in pending or st == "update" and (i, j) in pending:
                cell_fill = "pending"
            elif st in ("insert",):
                cell_fill = "pending"
            c = b.frame(r, f"{cn}", w=w, h=25, fill=cell_fill, stroke="grid_line", sides="r",
                        layout="horizontal", pad=[0, 8, 0, 8], cross="center",
                        main="max" if align == "right" else None)
            col = "text_muted" if j == 0 else ("null_value" if is_null else "text")
            if j == 0 and st in ("insert", "delete"):
                col = "on_accent"
            txt = "[NULL]" if is_null else str(v)
            t = b.text(c, txt, size=12.5 if j else 11, mono=j > 0, color=col, italic=is_null)
            if st == "delete" and j:
                b.cmd("node.set", {"ids": [{"$ref": t}], "props": {"textDecoration": "strikethrough",
                                                                  "fill": {"$var": "text_muted"}}})
            if focus_cell == (i, j):
                b.cmd("node.set", {"ids": [{"$ref": c}], "props": {
                    "stroke": {"$var": "focus"}, "strokeTopWeight": 1, "strokeRightWeight": 1,
                    "strokeBottomWeight": 1, "strokeLeftWeight": 1}})
        b.frame(r, "rest", h=25, sh="fill")
    return g


def grid_toolbar(b: B, parent, info="row 5 of 200", save=True):
    f = b.frame(parent, "Grid footer", h=34, sh="fill", fill="panel", stroke="border", sides="t",
                layout="horizontal", pad=[0, 8, 0, 8], gap=6, cross="center")
    if save:
        sb = b.frame(f, "Save", h=24, fill="accent", radius="r", layout="horizontal", pad=[0, 10, 0, 8],
                     gap=5, cross="center", sh="hug")
        b.icon(sb, "save", color="on_accent")
        b.text(sb, "Save", size=12, weight=W_SEMI, color="on_accent")
        cb = b.frame(f, "Cancel", h=24, fill="button_bg", stroke="border", radius="r", layout="horizontal",
                     pad=[0, 10, 0, 10], cross="center", sh="hug")
        b.text(cb, "Cancel", size=12)
        separator(b, f, 18)
    for ic in ("plus", "trash", "refresh"):
        bt = b.frame(f, f"btn/{ic}", w=26, h=24, layout="horizontal", main="center", cross="center", radius="r")
        b.icon(bt, ic)
    b.frame(f, "spacer", h=1, sh="fill")
    b.text(f, info, size=11.5, color="text_secondary")
    b.text(f, "200 rows · 38 ms", size=11.5, color="text_muted")
    return f


def filter_bar(b: B, parent, where="", order=None):
    f = b.frame(parent, "Filter bar", h=34, sh="fill", fill="panel", stroke="border", sides="b",
                layout="horizontal", pad=[0, 8, 0, 8], gap=6, cross="center")
    w = b.frame(f, "WHERE", h=24, sh="fill", fill="input_bg", stroke="border", radius="r",
                layout="horizontal", pad=[0, 8, 0, 8], gap=8, cross="center")
    b.text(w, "WHERE", size=11, weight=W_BOLD, color="syn_keyword", mono=True)
    if where:
        for s, col, kw in tokenize(where):
            b.text(w, s.replace(" ", " "), size=12.5, mono=True, color=col,
                   weight=W_BOLD if kw == "kw" else W_REG)
    else:
        b.text(w, "Filter results", size=12, color="text_muted")
    if order:
        chip = b.frame(f, "ORDER BY chip", h=22, fill="selection", radius=11, layout="horizontal",
                       pad=[0, 8, 0, 8], gap=4, cross="center", sh="hug")
        b.icon(chip, "sort", color="accent")
        b.text(chip, order, size=11.5, weight=W_MED, mono=True)
        b.icon(chip, "close", color="text_muted")
    bt = b.frame(f, "btn/sort", w=26, h=24, layout="horizontal", main="center", cross="center", radius="r")
    b.icon(bt, "sort")
    seg = b.frame(f, "view mode", h=24, fill="input_bg", stroke="border", radius="r", layout="horizontal",
                  pad=1, sh="hug", cross="center")
    for lbl, on in (("Grid", True), ("Text", False), ("JSON", False)):
        s = b.frame(seg, lbl, h=22, fill="elevated" if on else None, layout="horizontal", pad=[0, 9, 0, 9],
                    cross="center", sh="hug", radius="r")
        b.text(s, lbl, size=11.5, weight=W_SEMI if on else W_REG, color="text" if on else "text_secondary")
    return f


# --- right panel -----------------------------------------------------------------------
def right_panel(b: B, parent, rec_row=4):
    p = b.frame(parent, "Side panel", w=300, sv="fill", fill="panel", stroke="border", sides="l",
                layout="vertical")
    tabs_strip(b, p, [("Record", True), ("Value", False), ("Properties", False)], h=30, name="panel tabs")
    sub = b.frame(p, "record title", h=26, sh="fill", layout="horizontal", pad=[0, 10, 0, 10], cross="center")
    b.text(sub, f"orders · id = {DATA[rec_row][0]}", size=11.5, weight=W_SEMI, color="text_secondary")
    rec = DATA[rec_row]
    names = [c[0] for c in COLS[1:]]
    for k, v in zip(names, rec):
        r = b.frame(p, f"field/{k}", h=24, sh="fill", stroke="grid_line", sides="b", layout="horizontal",
                    pad=[0, 10, 0, 10], cross="center")
        kf = b.frame(r, "k", w=96, h=24, layout="horizontal", cross="center")
        b.text(kf, k, size=11.5, color="text_secondary")
        b.text(r, "[NULL]" if v is None else str(v), size=12, mono=True,
               color="null_value" if v is None else "text", italic=v is None)
    # pending changes
    pc = b.frame(p, "Pending changes", sh="fill", layout="vertical", pad=10, gap=8)
    hd = b.frame(pc, "hd", sh="fill", h=18, layout="horizontal", gap=6, cross="center")
    b.icon(hd, "history", color="warning")
    b.text(hd, "Pending changes", size=12, weight=W_SEMI, sh="fill")
    cnt = b.frame(hd, "count", h=18, fill="pending", radius=9, layout="horizontal", pad=[0, 7, 0, 7],
                  cross="center", sh="hug")
    b.text(cnt, "1", size=11, weight=W_BOLD, color="warning")
    sq = b.frame(pc, "sql preview", sh="fill", fill="editor_bg", stroke="border", radius="r", layout="vertical",
                 pad=8, gap=2)
    for ln in ["UPDATE public.orders", "SET status = 'shipped'", "WHERE id = 10422;"]:
        row = b.frame(sq, "l", sh="fill", layout="horizontal", h=18, cross="center")
        for s, col, kw in tokenize(ln):
            b.text(row, s.replace(" ", " "), size=12, mono=True, color=col,
                   weight=W_BOLD if kw == "kw" else W_REG)
    bt = b.frame(pc, "buttons", sh="fill", layout="horizontal", gap=6)
    s1 = b.frame(bt, "Save & commit", h=24, fill="accent", radius="r", layout="horizontal", pad=[0, 10, 0, 10],
                 cross="center", sh="hug")
    b.text(s1, "Save & commit", size=12, weight=W_SEMI, color="on_accent")
    s2 = b.frame(bt, "Discard", h=24, fill="button_bg", stroke="border", radius="r", layout="horizontal",
                 pad=[0, 10, 0, 10], cross="center", sh="hug")
    b.text(s2, "Discard", size=12)
    # stats
    st = b.frame(p, "Query statistics", sh="fill", sv="fill", stroke="border", sides="t", layout="vertical",
                 pad=10, gap=6)
    b.text(st, "Query statistics", size=12, weight=W_SEMI)
    for k, v in [("Fetch", "38 ms"), ("Rows", "200"), ("Updated", "0"), ("Transaction", "open · 1 stmt")]:
        r = b.frame(st, k, sh="fill", h=18, layout="horizontal", cross="center")
        b.text(r, k, size=11.5, color="text_secondary", sh="fill")
        b.text(r, v, size=11.5, mono=True, color="warning" if k == "Transaction" else "text")
    return p


# ----------------------------------------------------------------------------- screens
def shell(b: B, page_parent, name, mode, x, y, w=1920, h=1080, title="shop.public @ prod-postgres — RBeaver",
          pending=1, manual=True, status_left=None):
    root = b.frame(page_parent, name, w=w, h=h, x=x, y=y, fill="app_bg", layout="vertical")
    b.set_mode(root, mode)
    title_bar(b, root, title)
    menu_bar(b, root)
    toolbar(b, root, manual=manual, pending=pending)
    body = b.frame(root, "Body", sh="fill", sv="fill", layout="horizontal")
    return root, body


def finish(b: B, root, **kw):
    status_bar(b, root, **kw)


def workspace(b: B, mode, x, y, name=None):
    root, body = shell(b, None, name or f"Workspace — {mode}", mode, x, y)
    navigator(b, body)
    center = b.frame(body, "Editor area", sh="fill", sv="fill", layout="vertical", fill="editor_bg")
    tabs_strip(b, center, [("Script-1.sql", True, "file", "prod-postgres", True),
                           ("orders", False, "table", "shop.public"),
                           ("Script-2.sql", False, "file", "analytics-mysql"),
                           ("migrate_v42.sql", False, "file", "staging-postgres")], name="Editor tabs")
    code_block(b, center, SQL, cur=13)
    tabs_strip(b, center, [("orders", True, "table", "200 rows"), ("Statistics 1", False),
                           ("Execution Log", False), ("Output", False)], h=30, name="Result tabs")
    filter_bar(b, center)
    data_grid(b, center, pending={(1, 3)}, h=430)
    grid_toolbar(b, center)
    right_panel(b, body)
    finish(b, root)
    return root


def scrim_dialog(b: B, mode, x, y, name, dw, dh, base="workspace"):
    outer = b.frame(None, name, w=1920, h=1080, x=x, y=y, fill="app_bg")
    b.set_mode(outer, mode)
    ws = workspace_min(b, outer, mode)
    b.rect(outer, 1920, 1080, "#0000008C", x=0, y=0, name="scrim")
    dlg = b.frame(outer, "Dialog", w=dw, h=dh, x=(1920 - dw) // 2, y=(1080 - dh) // 2, fill="panel",
                  stroke="border", radius=6, layout="vertical")
    b.cmd("node.set", {"ids": [{"$ref": dlg}], "props": {"effects": [
        {"type": "dropShadow", "color": "#00000066", "offset": [0, 16], "radius": 48}]}})
    return outer, dlg


def workspace_min(b: B, parent, mode):
    """A quieter workspace used behind dialogs (no right panel)."""
    root = b.frame(parent, "Workspace (behind)", w=1920, h=1080, x=0, y=0, fill="app_bg", layout="vertical")
    title_bar(b, root, "RBeaver")
    menu_bar(b, root)
    toolbar(b, root, pending=0, manual=False)
    body = b.frame(root, "Body", sh="fill", sv="fill", layout="horizontal")
    navigator(b, body, rows=NAV[:1] + NAV[32:], selected=None)
    center = b.frame(body, "Editor area", sh="fill", sv="fill", layout="vertical", fill="editor_bg")
    tabs_strip(b, center, [("Script-1.sql", True, "file", "prod-postgres")], name="Editor tabs")
    code_block(b, center, SQL[:12], cur=None)
    status_bar(b, root, left=("No active connection",), items_right=("RBeaver 0.1.0",))
    return root


def dialog_header(b: B, dlg, title, subtitle, badge=None):
    """A band from edge to edge, like the title area of DBeaver's wizards. `badge`: logo of the engine, before the close
    button."""
    hd = b.frame(dlg, "header", sh="fill", h=64, fill="dialog_header", stroke="border", sides="b", layout="horizontal",
                 pad=[0, 18, 0, 18], gap=12, cross="center")
    col = b.frame(hd, "titles", sh="fill", sv="hug", layout="vertical", gap=3)
    b.text(col, title, size=15, weight=W_SEMI)
    if subtitle:
        b.text(col, subtitle, size=13, color="text_secondary")
    if badge:
        engine_badge(b, hd, badge, size=28)
    b.icon(hd, "close", color="text_muted")


def button(b: B, parent, label, primary=False, ghost=False, icon=None, w=None):
    f = b.frame(parent, f"button/{label}", h=30, w=w, sh=None if w else "hug",
                fill="control_accent" if primary else (None if ghost else "button_bg"),
                stroke=None if primary or ghost else "border", radius="r", layout="horizontal",
                pad=[0, 14, 0, 14], gap=6, cross="center", main="center")
    if icon:
        b.icon(f, icon, color="on_accent" if primary else "icon")
    b.text(f, label, size=12.5, weight=W_SEMI if primary else W_MED, color="on_accent" if primary else "text")
    return f


def dialog_footer(b: B, dlg, left=("Test Connection ...",), right=(("< Back", False), ("Next >", False),
                                                                      ("Cancel", False), ("Finish", True))):
    ft = b.frame(dlg, "footer", sh="fill", h=56, stroke="section_border", sides="t", layout="horizontal",
                 pad=[0, 20, 0, 20], gap=8, cross="center")
    for l in left:
        button(b, ft, l)
    b.frame(ft, "spacer", h=1, sh="fill")
    for l, p in right:
        button(b, ft, l, primary=p)


ENGINE_TILES = [("PostgreSQL", "pg", "SQL", True), ("MySQL", "my", "SQL", False), ("MariaDB", "my", "SQL", False),
                ("SQLite", "sl", "Embedded", False), ("ClickHouse", "ch", "Analytical", False),
                ("SQL Server", "pg", "SQL", False), ("DuckDB", "ch", "Embedded", False),
                ("Oracle", "or", "SQL", False)]


def vertical_tabs(b: B, parent, entries, selected, w):
    """DBeaver's vertical tabs: the wizard's categories and the sections of the table editor."""
    for name, icon in entries:
        on = name == selected
        r = b.frame(parent, name, w=w, h=26, fill="panel" if on else "section_bg", stroke="section_border",
                    sides="tb" if on else "rb", layout="horizontal", pad=[0, 5, 0, 5], gap=6, cross="center")
        b.icon(r, icon, color="accent" if on else "icon")
        b.text(r, name, size=13, weight=W_SEMI if on else W_REG)


def connection_picker(b: B, mode, x, y):
    """references: light-06-connect-select-driver. A click selects, a double-click, Enter or "Next >" goes on; the arrow
    keys move the selection, also while the filter has the keyboard. What "Next >" opens is always on screen: another
    category or filter selects its first database. "No matching databases" in the middle when there is none.
    Not built: Timeseries / NoSQL … categories without an engine here, sorting, the links below the list."""
    outer, dlg = scrim_dialog(b, mode, x, y, f"New connection 1 · engine — {mode}", 760, 560)
    dialog_header(b, dlg, "Select your database", "Create a new database connection. Select your database from the list below.")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="vertical", pad=[12, 18, 0, 18], gap=10)
    top = b.frame(body, "filter row", sh="fill", h=30, layout="horizontal", pad=[0, 36, 0, 167], cross="center")
    s = b.frame(top, "filter", sh="fill", h=30, fill="input_bg", stroke="control_accent", radius="r", layout="horizontal",
                pad=[0, 8, 0, 8], cross="center")
    b.text(s, "Type part of database/driver name to filter", size=13, color="text_muted")
    row = b.frame(body, "categories and databases", sh="fill", sv="fill", layout="horizontal")
    cats = b.frame(row, "categories", w=163, sv="fill", layout="vertical", pad=[16, 0, 0, 0])
    vertical_tabs(b, cats, [("All", "database"), ("Popular", "database"), ("SQL", "folder"), ("Analytical", "folder"),
                            ("Embedded", "folder")], "All", 163)
    grid = b.frame(row, "databases", sh="fill", sv="fill", fill="panel", stroke="section_border", sides="l",
                   layout="horizontal", pad=11, gap=6, wrap=True)
    b.cmd("node.set", {"ids": [{"$ref": grid}], "props": {"crossGap": 6}})
    for name, kind, _, sel in ENGINE_TILES:
        t = b.frame(grid, f"engine/{name}", w=98, h=106, fill="tree_selection" if sel else None, radius="r",
                    layout="vertical", pad=[9, 4, 9, 4], gap=10, cross="center")
        engine_badge(b, t, kind, size=56)
        b.text(t, name, size=12, color="tree_selection_text" if sel else "text")
    dialog_footer(b, dlg, left=())
    return outer


def field(b: B, parent, label, value, w=None, sh="fill", mono=False, placeholder=False, focus=False):
    col = b.frame(parent, f"field/{label}", w=w, sh=None if w else sh, layout="vertical", gap=5, sv="hug")
    b.text(col, label, size=11.5, weight=W_MED, color="text_secondary")
    inp = b.frame(col, "input", sh="fill", h=28, fill="input_bg", stroke="focus" if focus else "border",
                  radius="r", layout="horizontal", pad=[0, 9, 0, 9], cross="center")
    b.text(inp, value, size=12.5, mono=mono, color="text_muted" if placeholder else "text")
    return col


def checkbox(b: B, parent, label, on=True):
    r = b.frame(parent, f"check/{label}", sh="hug", h=20, layout="horizontal", gap=8, cross="center")
    box = b.frame(r, "box", w=16, h=16, fill="control_accent" if on else "input_bg", stroke=None if on else "input_border",
                  radius=3, layout="horizontal", main="center", cross="center")
    if on:
        b.icon(box, "check", color="on_accent", size=16)
    b.text(r, label, size=12.5)
    return r


def host_key_dialog(b: B, mode, x, y):
    """Asked once per SSH server, with ssh's own wording; "No" is the default."""
    outer, dlg = scrim_dialog(b, mode, x, y, f"SSH host key — {mode}", 560, 270)
    dialog_header(b, dlg, "Unknown SSH host key", "bastion.internal:22")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="vertical", pad=20, gap=8)
    b.text(body, "The authenticity of host 'bastion.internal:22' can't be established.", size=12.5)
    b.text(body, "ssh-ed25519 key fingerprint is", size=12.5)
    b.text(body, "SHA256:uNiVztksCsDhcc0u9e8BrDJkSvrSVLKfVgKmpGtA9zA", size=12, mono=True)
    b.text(body, "Are you sure you want to continue connecting?", size=12.5)
    r = b.frame(body, "buttons", sh="fill", sv="hug", layout="horizontal", gap=8, main="max")
    button(b, r, "No")
    button(b, r, "Yes", primary=True)


def ssh_question_dialog(b: B, mode, x, y):
    """What an SSH server asks during sign-in besides the password, in its own words. After a wrong answer the same
    dialog has "The server didn't accept the answer. Try again." in red above the question."""
    outer, dlg = scrim_dialog(b, mode, x, y, f"SSH sign-in — {mode}", 460, 240)
    dialog_header(b, dlg, "SSH sign-in", "deploy@bastion.internal:22")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="vertical", pad=20, gap=10)
    field(b, body, "Verification code:", "••••••", focus=True)
    dialog_footer(b, dlg, left=(), right=(("Cancel", False), ("OK", True)))
    return outer


def dangerous_query_dialog(b: B, mode, x, y):
    """Before DELETE / UPDATE without WHERE, TRUNCATE and DROP. The red line only for production connections; "No" and
    Esc run nothing. In the main toolbar the active connection has the same colour (conn_prod, or conn_test)."""
    outer, dlg = scrim_dialog(b, mode, x, y, f"Confirm query execution — {mode}", 560, 290)
    dialog_header(b, dlg, "Confirm query execution", "prod-postgres")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="vertical", pad=20, gap=8)
    note = b.frame(body, "production", sh="fill", h=34, fill="conn_prod", radius="r", layout="horizontal", pad=[0, 8, 0, 8],
                   cross="center")
    b.text(note, "This is a production connection.", size=12.5)
    b.text(body, "DELETE without a WHERE clause removes every row of orders.", size=12.5)
    b.text(body, "About 1,204,331 rows.", size=11.5, color="text_muted")
    b.text(body, "Are you sure you want to continue?", size=12.5)
    r = b.frame(body, "buttons", sh="fill", sv="hug", layout="horizontal", gap=8, main="max")
    button(b, r, "No")
    button(b, r, "Yes", primary=True)
    return outer


def confirm_close_dialog(b: B, mode, x, y):
    """Closing (✕, Ctrl+W, File > Close) a result, script, table or diagram with changes that aren't in the database yet.
    Cancel and Esc keep it open; without such changes nothing is asked."""
    outer, dlg = scrim_dialog(b, mode, x, y, f"Unsaved changes — {mode}", 480, 170)
    dialog_header(b, dlg, "Unsaved changes", "")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="vertical", pad=20, gap=8)
    b.text(body, "“orders 1” has changes that aren't in the database yet. If you close it, they are lost.", size=12.5)
    r = b.frame(body, "buttons", sh="fill", sv="hug", layout="horizontal", gap=8, main="max")
    button(b, r, "Cancel")
    button(b, r, "Close without saving", primary=True)
    return outer


def update_dialog(b: B, mode, x, y):
    """Opened by "Update" at the right end of the main toolbar (shown only while a new release waits, as in
    light-menu-08-help) and by Help > Check for Updates. A progress bar replaces nothing, it appears under the notes.
    Installed on Windows / AppImage: "Update and restart"; macOS: "Download"; other copies: "Open download page"."""
    outer, dlg = scrim_dialog(b, mode, x, y, f"Update available — {mode}", 640, 420)
    dialog_header(b, dlg, "Update available", "RBeaver 0.2.0 · you have 0.1.0")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="vertical", pad=20, gap=8)
    for line in ("Release notes, as published on GitHub.",):
        b.text(body, line, size=12.5)
    dialog_footer(b, dlg, left=("Skip this version",), right=(("Later", False), ("Update and restart", True)))
    return outer


def find_actions(b: B, mode, x, y):
    """Ctrl+3, DBeaver's "Find Actions": a popup under the toolbar. Results in three groups (Commands, Tables, Scripts),
    best match first; arrows move, Enter runs, Esc or a click outside closes. Tables show their connection at the right,
    commands their shortcut."""
    outer = b.frame(None, f"Find Actions — {mode}", w=1920, h=1080, x=x, y=y, fill="app_bg")
    b.set_mode(outer, mode)
    workspace_min(b, outer, mode)
    pop = dbv_box(b, outer, "Find Actions", 680, 80, 560, 190, fill="panel", stroke="border")
    inp = dbv_box(b, pop, "Query", 8, 8, 544, 24, fill="input_bg", stroke="input_border")
    dbv_t(b, inp, "or", 6, 12)
    rows = (("Commands", None, None), ("Format SQL", "play", "Shift+Ctrl+F"), ("Tables", None, None),
            ("orders", "table", "demo-shop.sqlite"), ("order_items", "table", "demo-shop.sqlite"))
    for i, (label, icon, detail) in enumerate(rows):
        row = dbv_box(b, pop, label, 8, 40 + i * 24, 544, 22, fill="selection" if i == 1 else None)
        if icon:
            dbv_icon(b, row, icon, 7, 4, "accent", size=14)
            dbv_t(b, row, detail, 420, 11, color="text_muted")
        dbv_t(b, row, label, 28 if icon else 0, 11, size=UI if icon else 11.5, color="text" if icon else "text_secondary")
    return outer


def execution_plan(b: B, mode, x, y):
    """Shift+Ctrl+E: the result tab "Execution plan - 1" shows a tree in place of the grid ("Text" shows the raw answer).
    Columns without numbers on an engine are left out. The bar under a cost is the step's own share of the plan; steps from
    25 % are in the warning colour, from 50 % in the danger colour, and full table scans are never plain. Advice below."""
    outer = b.frame(None, f"Execution plan — {mode}", w=1920, h=1080, x=x, y=y, fill="app_bg")
    b.set_mode(outer, mode)
    workspace_min(b, outer, mode)
    pane = dbv_box(b, outer, "Execution plan", 480, 620, 1000, 200, fill="panel", stroke="border")
    head = dbv_box(b, pane, "header", 0, 0, 1000, 22, fill="elevated")
    cols = ((8, "Operation"), (420, "Details"), (780, "Cost"), (890, "Rows"), (930, "Time, ms"))
    for cx, label in cols:
        dbv_t(b, head, label, cx, 11)
    rows = ((0, "Hash Join", "Hash Cond: (o.customer_id = c.id)", "52.19", "40", 14, "accent", "text"),
            (1, "Seq Scan on orders o", "Filter: (status = 'new')", "45.00", "40", 86, "danger", "danger"),
            (1, "Hash", "", "1.04", "4", 2, "accent", "text"))
    for i, (depth, op, detail, cost, n, bar, heat, fg) in enumerate(rows):
        row = dbv_box(b, pane, op, 0, 22 + i * 22, 1000, 22)
        dbv_t(b, row, op, 8 + depth * 18, 11, color=fg)
        dbv_t(b, row, detail, 420, 11, color="text_secondary")
        dbv_t(b, row, cost, 775, 11, color=fg)
        dbv_t(b, row, n, 900, 11, color=fg)
        b.rect(row, bar, 2, heat, x=816 - bar, y=18)
    dbv_t(b, pane, "Every row of orders is read. An index on (status) may help.", 8, 110, color="text_secondary")
    return outer


def ai_settings_dialog(b: B, mode, x, y):
    """Opened by the gear in the AI Chat view, by "Set up AI assistant…" and by the ▾ of the toolbar's AI button.
    "Turn off AI" shows only once it is set up."""
    outer, dlg = scrim_dialog(b, mode, x, y, f"AI settings — {mode}", 560, 400)
    dialog_header(b, dlg, "AI settings", "Claude, by Anthropic")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="vertical", pad=20, gap=10)
    field(b, body, "API key", "Saved in the OS keychain", placeholder=True)
    b.text(body, "Without a key, RBeaver uses your “ant auth login” sign-in or the ANTHROPIC_API_KEY variable.",
           size=11.5, color="text_muted")
    field(b, body, "Model", "Claude Opus 5.6  ▾", w=220)
    checkbox(b, body, "Send table and column names with new conversations")
    for line in ("Your questions, and any query you attach with its error message, go to Anthropic and are",
                 "billed to your account. Rows and passwords are never sent. SQL from the assistant is never",
                 "run by itself."):
        b.text(body, line, size=12, color="text_secondary")
    dialog_footer(b, dlg, left=("Turn off AI",), right=(("Cancel", False), ("Save", True)))
    return outer


def mock_data_dialog(b: B, mode, x, y):
    """DBeaver's "Generate mock data", from the context menu of a table (between "ER diagram" and the separator).
    The menu item is disabled on read-only and production connections."""
    outer, dlg = scrim_dialog(b, mode, x, y, f"Generate mock data — {mode}", 520, 280)
    dialog_header(b, dlg, "Generate mock data", "orders · Sample Database")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="vertical", pad=20, gap=10)
    field(b, body, "Number of rows", "100", w=80)
    for line in ("Adds made-up rows that suit the column names and types. Foreign keys point to",
                 "rows that exist. Either every row is added or none."):
        b.text(body, line, size=12, color="text_secondary")
    dialog_footer(b, dlg, left=(), right=(("Cancel", False), ("Generate", True)))
    return outer


def compare_dialog(b: B, mode, x, y, data=False):
    """DBeaver's Compare, in one dialog. "Compare schemas…" is in the context menu of a schema (of the connection for
    SQLite), "Compare data…" in that of a table, both after "ER diagram". Changes that can lose data or fail are red;
    those that drop a table or column start unticked. "Open script" opens an SQL editor on the target, it runs nothing."""
    title = "Compare data" if data else "Compare schemas"
    outer, dlg = scrim_dialog(b, mode, x, y, f"{title} — {mode}", 660, 460)
    dialog_header(b, dlg, title, "What has to change in the target to make it like the source")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="vertical", pad=20, gap=10)
    for side, conn in (("Source", "dev-postgres"), ("Target", "prod-postgres")):
        r = b.frame(body, side, sh="fill", sv="hug", layout="horizontal", gap=8, cross="center")
        b.text(r, side, size=12, color="text_secondary")
        field(b, r, "", f"{conn}  ▾", w=170)
        field(b, r, "", "public  ▾", w=130)
        if data:
            field(b, r, "", "orders  ▾", w=150)
    button(b, body, "Compare")
    if data:
        b.text(body, "3 to add, 1 to change, 2 only in the target, 40 equal.", size=12.5)
        checkbox(b, body, "Delete the rows that are only in the target", False)
    else:
        b.text(body, "customers", size=12.5, weight=W_SEMI)
        checkbox(b, body, "Add column phone text")
        checkbox(b, body, "Drop column fax", False)
        b.text(body, "Red: can lose data, or fail because of existing rows. Checks, triggers and views aren't compared.",
               size=11.5, color="text_muted")
    dialog_footer(b, dlg, left=(), right=(("Cancel", False), ("Open script", True)))
    return outer


def git_dialog(b: B, mode, x, y, history=False):
    """"Commit…" and "Show in History" (EGit's names) in the context menu of the Scripts folder in the Files view; the
    history also of one script, where "Open this version" opens it in a new editor. Without a repository there is only
    "Create Git repository"."""
    title = "History" if history else "Commit changes"
    outer, dlg = scrim_dialog(b, mode, x, y, f"{title} — {mode}", 860, 400 if history else 520)
    dialog_header(b, dlg, title, "Report.sql" if history else "Scripts")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="vertical", pad=20, gap=10)
    r = b.frame(body, "split", sh="fill", h=320 if not history else 240, layout="horizontal", gap=8)
    lst = b.frame(r, "list", w=270, sv="fill", layout="vertical", gap=6)
    if history:
        b.text(lst, "Add the report", size=12.5)
        b.text(lst, "2026-12-24 20:12 · Asha", size=11, color="text_muted")
    else:
        checkbox(b, lst, "Report.sql   new")
    diff = b.frame(r, "diff", sh="fill", sv="fill", fill="editor_bg", stroke="border", layout="vertical", pad=6)
    b.text(diff, "+SELECT 1;", size=12, color="success")
    if not history:
        field(b, body, "Commit message", "Add the report")
    dialog_footer(b, dlg, left=(), right=(("Close", False), ("Open this version", True)) if history else
                  (("Cancel", False), ("Commit", True)))
    return outer


def oracle_settings(b: B, mode, x, y, kind="Basic"):
    """DBeaver's Oracle page: Connection Type (Basic / TNS / Custom) decides the fields above the sign-in block.
    No SSL tab: TLS is chosen in the TNS entry or the custom connect string (tcps). SSH is offered for Basic only."""
    outer, dlg = scrim_dialog(b, mode, x, y, f"New connection 2 · Oracle {kind} — {mode}", 920, 640)
    dialog_header(b, dlg, "Connection settings — Oracle", "prod-oracle · 10.0.4.20")
    tabs_strip(b, dlg, [("Main", True)], h=34, name="settings tabs", fill="panel")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="vertical", pad=20, gap=16)
    field(b, body, "Connection name", "prod-oracle")
    field(b, body, "Connection Type", f"{kind}  ▾", w=180)
    if kind == "Basic":
        r = b.frame(body, "r1", sh="fill", sv="hug", layout="horizontal", gap=12)
        field(b, r, "Host", "10.0.4.20", mono=True)
        field(b, r, "Port", "1521", w=110, mono=True)
        r = b.frame(body, "r2", sh="fill", sv="hug", layout="horizontal", gap=12)
        field(b, r, "Database", "FREEPDB1", mono=True)
        field(b, r, "", "Service Name  ▾", w=140)
    elif kind == "TNS":
        field(b, body, "Network Alias", "PROD_HIGH", mono=True)
        field(b, body, "TNS Path", "~/oracle/network/admin", mono=True)
    else:
        field(b, body, "Connect string", "tcps://db.example.com:2484/prod.example.com", mono=True)
    r = b.frame(body, "r3", sh="fill", sv="hug", layout="horizontal", gap=12)
    field(b, r, "Username", "app_readonly", mono=True)
    field(b, r, "Role", "Normal  ▾", w=140)
    field(b, body, "Password", "••••••••••••")
    checkbox(b, body, "Read-only connection", True)
    dialog_footer(b, dlg)
    return outer


def connection_settings(b: B, mode, x, y, tab="Main"):
    outer, dlg = scrim_dialog(b, mode, x, y, f"New connection 2 · {tab} — {mode}", 920, 640)
    # a saved connection: "Settings of “prod-postgres”", and "Cancel" / "Save" instead of the wizard's buttons
    dialog_header(b, dlg, "PostgreSQL", "Connection settings", badge="pg")
    tabs_strip(b, dlg, [(t, t == tab) for t in ("Main", "Driver properties", "SSH", "SSL")],
               h=34, name="settings tabs", fill="panel")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="vertical", pad=18, gap=8)
    if tab == "Main":
        # reference: light-08-connect-settings. An empty name is filled in: "PostgreSQL@localhost", or the name of the file;
        # a second one with the same name gets " 2". Production ticks "Read-only connection".
        def line(label):
            r = b.frame(body, f"row/{label}", sh="fill", h=30, layout="horizontal", gap=8, cross="center")
            b.text(b.frame(r, "label", w=150, h=30, layout="horizontal", cross="center"), label, size=13)
            return r

        def box(parent, value, w=None, focus=False, placeholder=False):
            i = b.frame(parent, "input", w=w, sh=None if w else "fill", h=30, fill="input_bg",
                        stroke="control_accent" if focus else "input_border", radius="r", layout="horizontal",
                        pad=[0, 8, 0, 8], cross="center")
            b.text(i, value, size=13, color="text_muted" if placeholder else "text")

        b.text(body, "Server", size=12, weight=W_SEMI)
        # "URL" makes the URL editable and the fields below it grey; they are filled from what is typed. Under it, in the
        # warning colour: "Not used by RBeaver: gssEncMode", in red: what is wrong with the URL. Oracle has no such lines.
        r = line("Connect by:")
        for name, on in (("Host", True), ("URL", False)):
            b.ellipse(r, 16, "control_accent" if on else "input_bg", name=f"radio/{name}")
            b.text(r, name, size=13)
        box(line("URL:"), "jdbc:postgresql://10.0.4.12:5432/shop", placeholder=True)
        r = line("Host:")
        box(r, "10.0.4.12")
        b.text(r, "Port:", size=13)
        box(r, "5432", w=112)
        box(line("Database:"), "shop")
        b.text(body, "Authentication", size=12, weight=W_SEMI)
        box(line("Username:"), "app_readonly", w=296)
        r = line("Password:")
        box(r, "••••••••••••", w=296, focus=True)
        b.text(r, "Saved in the OS keychain · never written to connections.toml", size=12, color="text_muted")
        b.text(body, "Connection details", size=12, weight=W_SEMI)
        r = line("Connection type:")
        button(b, r, "Production  ▾", w=168)
        checkbox(b, r, "Read-only connection", True)
        box(line("Connection name:"), "PostgreSQL@10.0.4.12", placeholder=True)
    elif tab == "Driver properties":
        # No reference shot of this page. Only properties RBeaver's drivers act on, by their JDBC names; the description is the
        # tooltip. An empty value is the default, shown grey. A list for true / false and for fixed choices. No tab for Oracle.
        for name, value, is_set in (("Name", "Value", True), ("ApplicationName", "RBeaver", False), ("connectTimeout", "30", True),
                                    ("options", "", False), ("tcpKeepAlive", "true  ▾", True)):
            head = name == "Name"
            r = b.frame(body, f"property/{name}", sh="fill", h=26 if head else 30, fill="grid_header" if head else None,
                        stroke="border" if head else None, layout="horizontal", cross="center")
            b.text(b.frame(r, "name", w=220, h=26, layout="horizontal", pad=[0, 8, 0, 8], cross="center"), name, size=13)
            v = b.frame(r, "value", sh="fill", h=26 if head else 30, fill=None if head else "input_bg",
                        stroke=None if head else "input_border", radius="r", layout="horizontal", pad=[0, 8, 0, 8], cross="center")
            b.text(v, value, size=13, color="text" if is_set else "text_muted")
    elif tab == "SSH":
        # reference: light-17-connect-ssh-tab, light-18-connect-ssh-auth-methods. "+ SSH" at the right of the tab row
        # adds this tab, the x on the tab removes it. Password shows one "Password" field instead of the key fields, Agent
        # shows none. "Jump servers" opens to the same fields for each server, in the order they are gone through.
        # Not built yet: "Advanced settings", variables, the documentation link.
        b.text(body, "Settings", size=12, weight=W_SEMI)
        r = b.frame(body, "r1", sh="fill", sv="hug", layout="horizontal", gap=12)
        field(b, r, "Host/IP:", "bastion.internal", mono=True)
        field(b, r, "Port:", "22", w=110, mono=True)
        field(b, body, "User Name:", "deploy", mono=True)
        field(b, body, "Authentication Method:", "Public Key  ▾", w=180)
        field(b, body, "Private Key:", "~/.ssh/id_ed25519", mono=True)
        r = b.frame(body, "r2", sh="fill", sv="hug", layout="horizontal", gap=12, cross="center")
        field(b, r, "Passphrase:", "••••••••")
        checkbox(b, r, "Save credentials", True)
        b.text(body, "▸  Jump servers", size=12.5)
        button(b, body, "Test tunnel configuration")
    else:  # SSL
        checkbox(b, body, "Use SSL", True)
        field(b, body, "SSL mode", "verify-full  ▾")
        field(b, body, "CA certificate", "~/certs/rds-ca-2026.pem", mono=True)
        r = b.frame(body, "r", sh="fill", sv="hug", layout="horizontal", gap=12)
        field(b, r, "Client certificate", "Not set", placeholder=True)
        field(b, r, "Client key", "Not set", placeholder=True)
    ok = b.frame(body, "test result", sh="fill", h=34, fill="selection", radius="r", layout="horizontal",
                 pad=[0, 12, 0, 12], gap=8, cross="center")
    b.icon(ok, "check", color="success")
    b.text(ok, "Connected · PostgreSQL 17.2 · 41 ms", size=12.5, weight=W_MED)
    dialog_footer(b, dlg)
    return outer


COLUMNS = [
    ("id", "int8", True, "nextval('orders_id_seq')", "PK", False),
    ("customer_id", "int8", True, "", "FK → customers.id", False),
    ("status", "order_status", True, "'pending'", "", False),
    ("total", "numeric(12,2)", True, "0", "", False),
    ("currency", "bpchar(3)", True, "'USD'", "", False),
    ("created_at", "timestamptz", True, "now()", "", False),
    ("shipped_at", "timestamptz", False, "", "", False),
    ("note", "text", False, "", "", False),
    ("coupon_id", "int8", False, "", "FK → coupons.id", True),
]


def type_mark(b: B, parent, type_name, key=False):
    """DBeaver's column marks: "123" numbers, "AZ" text, a small key on primary keys."""
    number = type_name.startswith(("int", "numeric", "float", "serial", "bigint", "decimal"))
    m = b.frame(parent, "type mark", w=20, h=14, clip=False)
    b.text(m, "123" if number else "AZ", size=9, color="accent", x=0, y=1)
    if key:
        k = b.icon(m, "key", color="icon_function", size=8)
        b.cmd("node.set", {"ids": [{"$ref": k}], "props": {"x": 12, "y": 6}})
    return m


def table_editor(b: B, mode, x, y, section="Columns"):
    """references: light-02-table-editor, light-03-table-ddl, light-04-table-indexes. "Data" holds the results grid of the
    SQL editor, "Diagram" the ER diagram with this table selected. New rows have the colour of changed cells, deleted
    ones that of deleted cells, until the script "Save" opens was run. The pencil-like "Create New …" and the bin are on
    for Columns and Foreign Keys, off on read-only connections.
    Not built: Table Description, Triggers, Virtual, Length, Auto Increment, Description (the drivers don't read them)."""
    root, body = shell(b, None, f"Table editor — orders / {section} — {mode}", mode, x, y, pending=0, manual=False)
    navigator(b, body)
    center = b.frame(body, "Editor area", sh="fill", sv="fill", layout="vertical", fill="editor_bg")
    tabs_strip(b, center, [("Script-1.sql", False, "file", "prod-postgres"),
                           ("orders", True, "table", "shop.public", True)], name="Editor tabs")
    tabs_strip(b, center, [("Properties", True, "table"), ("Data", False, "grid"), ("Diagram", False, "schema")],
               h=33, name="object pages", fill="app_bg")
    props = b.frame(center, "properties", sh="fill", h=40, fill="app_bg", layout="horizontal", pad=[0, 6, 0, 6], gap=8,
                    cross="center")
    for label, value, w in (("Table Name:", "orders", 220), ("Schema:", "public", 140), ("Table Type:", "TABLE", 100)):
        b.text(props, label, size=12)
        inp = b.frame(props, label, w=w, h=26, fill="input_bg", stroke="border", radius="r", layout="horizontal",
                      pad=[0, 8, 0, 8], cross="center")
        b.text(inp, value, size=12.5)
    main = b.frame(center, "main", sh="fill", sv="fill", layout="horizontal")
    left = b.frame(main, "sections", w=130, sv="fill", layout="vertical", pad=[16, 0, 0, 0])
    for name, icon in (("Columns", "column"), ("Keys", "key"), ("Foreign Keys", "folder"), ("Indexes", "folder"),
                       ("References", "folder"), ("DDL", "text")):
        on = name == section
        r = b.frame(left, name, sh="fill", h=26, fill="panel" if on else "section_bg", stroke="section_border",
                    sides="tb" if on else "rb", layout="horizontal", pad=[0, 4, 0, 4], gap=6, cross="center")
        b.icon(r, icon, color="accent" if on else "icon")
        b.text(r, name, size=13, weight=W_SEMI if on else W_REG)
    if section == "DDL":
        code_block(b, main, ["CREATE TABLE public.orders (", "    id int8 NOT NULL,", "    customer_id int8 NOT NULL", ");"],
                   name="ddl", sv="fill")
    else:
        heads = [("Column Name", 190), ("#", 44), ("Data Type", 160), ("Not Null", 80), ("Default", 200)]
        lst = b.frame(main, section, sh="fill", sv="fill", layout="vertical")
        hd = b.frame(lst, "header", h=32, sh="fill", stroke="border", sides="b", layout="horizontal", cross="center")
        for n, w in heads:
            c = b.frame(hd, n, w=w, h=32, stroke="border", sides="r", layout="horizontal", pad=[0, 5, 0, 5], cross="center")
            b.text(c, n, size=13, color="text_secondary")
        for i, (n, typ, nn, dflt, key, new) in enumerate(COLUMNS):
            r = b.frame(lst, n, h=25, sh="fill", fill="pending" if new else None, layout="horizontal", cross="center")
            for (cn, w), v in zip(heads, (n, str(i + 1), typ, "[v]" if nn else "[ ]", dflt)):
                c = b.frame(r, cn, w=w, h=25, layout="horizontal", pad=[0, 5, 0, 5], gap=5, cross="center")
                if cn == "Column Name":
                    type_mark(b, c, typ, key == "PK")
                if cn == "#":
                    b.frame(c, "right-aligned", h=1, sh="fill")
                elif cn == "Not Null":
                    b.cmd("node.set", {"ids": [{"$ref": c}], "props": {"mainAlign": "center"}})
                b.text(c, v, size=13)
    tools = b.frame(center, "object toolbar", sh="fill", h=33, fill="app_bg", stroke="border", sides="t",
                    layout="horizontal", pad=[0, 6, 0, 6], gap=12, cross="center")
    for icon, label in (("refresh", "Refresh"), ("save", "Save"), ("undo", "Revert"), ("plus", ""), ("trash", "")):
        b.icon(tools, icon, color="accent")
        if label:
            b.text(tools, label, size=12, color="text_secondary")
    b.text(tools, "9 items", size=13)
    b.text(tools, "1 unsaved change", size=13, color="text_secondary")
    status_bar(b, root, left=("prod-postgres", "shop.public.orders", "Auto-commit"), items_right=("RBeaver 0.1.0",))
    return root


def grid_states(b: B, mode, x, y):
    root, body = shell(b, None, f"Data grid — pending changes — {mode}", mode, x, y, pending=3)
    navigator(b, body)
    center = b.frame(body, "Editor area", sh="fill", sv="fill", layout="vertical", fill="editor_bg")
    tabs_strip(b, center, [("Script-1.sql", False, "file", "prod-postgres"),
                           ("orders", True, "table", "shop.public", True)], name="Editor tabs")
    tabs_strip(b, center, [(t, t == "Data") for t in ("Properties", "Data", "Columns", "Keys", "Indexes",
                                                       "DDL", "ER Diagram")], h=32, name="object tabs")
    filter_bar(b, center, where="status IN ('processing', 'pending') AND total > 10", order="created_at DESC")
    data = [list(d) for d in DATA]
    data[1][2] = "shipped"
    rows = data[:14] + [[10437, 3381, "pending", "42.00", "USD", "2026-11-13 09:12:00", None, "Phone order"]]
    data_grid(b, center, data=rows, nrows=15, selected=1, pending={(1, 3), (4, 8)}, focus_cell=(1, 3),
              row_state={3: "delete", 14: "insert"}, sv="fill")
    # enum dropdown under the edited cell
    grid_toolbar(b, center, info="3 pending changes · row 2 of 200")
    side = b.frame(body, "Pending changes", w=380, sv="fill", fill="panel", stroke="border", sides="l",
                   layout="vertical")
    panel_header(b, side, "Pending changes (3)", icons=("undo",))
    code_block(b, side, ["BEGIN;",
                         "UPDATE public.orders",
                         "   SET status = 'shipped'",
                         " WHERE id = 10422;",
                         "DELETE FROM public.orders",
                         " WHERE id = 10424;",
                         "INSERT INTO public.orders",
                         "  (customer_id, status, total,",
                         "   currency, note)",
                         "VALUES (3381, 'pending', 42.00,",
                         "   'USD', 'Phone order');",
                         "COMMIT;"], name="SQL preview", sv="fill")
    bt = b.frame(side, "actions", sh="fill", h=52, stroke="border", sides="t", layout="horizontal",
                 pad=[0, 12, 0, 12], gap=8, cross="center")
    button(b, bt, "Save & commit", primary=True, icon="check")
    button(b, bt, "Discard all", icon="undo")
    finish(b, root, left=("prod-postgres", "shop.public", "Manual commit · 3 pending"),
           items_right=("Ln 2, Col status", "RBeaver 0.1.0"))
    # dropdown overlay (absolute, over the grid)
    dd = b.frame(root, "enum dropdown", w=170, h=170, x=300 + 44 + 84 + 118, y=28 + 26 + 40 + 32 + 32 + 34 + 30 + 50,
                 fill="elevated", stroke="border", radius="r", layout="vertical", pad=4, gap=0, absolute=True)
    b.cmd("node.set", {"ids": [{"$ref": dd}], "props": {"effects": [
        {"type": "dropShadow", "color": "#00000059", "offset": [0, 6], "radius": 18}]}})
    for v in ("pending", "processing", "shipped", "delivered", "cancelled", "refunded"):
        r = b.frame(dd, v, h=26, sh="fill", fill="selection" if v == "shipped" else None, radius="r",
                    layout="horizontal", pad=[0, 8, 0, 8], cross="center", gap=6)
        b.text(r, v, size=12.5, mono=True, sh="fill")
        if v == "shipped":
            b.icon(r, "check", color="accent")
    return root


ER_TABLES = {
    "customers": (60, 60, ["id int8 PK", "email text", "name text", "created_at timestamptz"]),
    "addresses": (60, 330, ["id int8 PK", "customer_id int8 FK", "line1 text", "city text", "country bpchar(2)"]),
    "orders": (420, 160, ["id int8 PK", "customer_id int8 FK", "status order_status", "total numeric",
                          "currency bpchar(3)", "created_at timestamptz", "coupon_id int8 FK"]),
    "order_items": (780, 60, ["id int8 PK", "order_id int8 FK", "product_id int8 FK", "qty int4", "price numeric"]),
    "products": (1140, 60, ["id int8 PK", "sku text", "name text", "category_id int8 FK", "supplier_id int8 FK"]),
    "payments": (780, 380, ["id int8 PK", "order_id int8 FK", "amount numeric", "method text"]),
    "shipments": (420, 520, ["id int8 PK", "order_id int8 FK", "carrier text", "shipped_at timestamptz"]),
    "coupons": (60, 600, ["id int8 PK", "code text", "pct numeric"]),
    "categories": (1140, 360, ["id int8 PK", "name text", "parent_id int8 FK"]),
    "suppliers": (1140, 560, ["id int8 PK", "name text", "country bpchar(2)"]),
}
ER_LINKS = [("addresses", "customers"), ("orders", "customers"), ("order_items", "orders"),
            ("order_items", "products"), ("payments", "orders"), ("shipments", "orders"),
            ("orders", "coupons"), ("products", "categories"), ("products", "suppliers")]


def er_menus(b: B, mode, x, y):
    """Context menus of the diagram: on the background, on a table, on a table's "Delete" submenus. Off on read-only
    connections. Nothing reaches the database from here: changes are collected and "Generate SQL" opens their script in an
    SQL editor. "Create New Foreign Key" is off for existing tables of SQLite and DuckDB, which can't add one."""
    root = b.frame(None, f"ER diagram menus — {mode}", w=760, h=260, x=x, y=y, fill="editor_bg")
    b.set_mode(root, mode)
    menus = (("Background", ("Create New Table",)),
             ("Table", ("Open table", "-", "Create New Column", "Create New Foreign Key", "-", "Delete Column  ▸",
                        "Delete Foreign Key  ▸", "Delete Table")),
             ("Delete Column", ("coupon_id", "status", "total")))
    for i, (name, items) in enumerate(menus):
        m = b.frame(root, f"menu/{name}", w=210, x=20 + i * 240, y=20, fill="panel", stroke="border", radius="r",
                    layout="vertical", sv="hug", pad=4)
        for item in items:
            if item == "-":
                b.frame(m, "separator", sh="fill", h=1, fill="border")
                continue
            r = b.frame(m, item, sh="fill", h=24, layout="horizontal", pad=[0, 10, 0, 10], cross="center")
            b.text(r, item, size=12.5)
    return root


def theme_menu(b: B, mode, x, y):
    """Window ▸ Appearance, and the same list in the "Theme:" box of the preferences: DBeaver's two themes, a line, ours."""
    m = b.frame(None, f"Theme menu — {mode}", w=210, x=x, y=y, fill="menu_bg", stroke="border", radius="r", layout="vertical",
                sv="hug", pad=4)
    b.set_mode(m, mode)
    for name in ALL_MODES:
        if name == OWN_MODES[0]:
            b.frame(m, "separator", sh="fill", h=1, fill="border")
        r = b.frame(m, name, sh="fill", h=24, layout="horizontal", pad=[0, 10, 0, 10], gap=6, cross="center")
        if name == mode:
            b.icon(r, "check")
        else:
            b.frame(r, "no mark", w=16, h=16)
        b.text(r, name, size=12.5)
    return m


def er_form_dialog(b: B, mode, x, y, kind="Table"):
    """"Create New Table", "Create New Column" and "Create New Foreign Key" of the diagram."""
    title = f"Create New {kind}"
    outer, dlg = scrim_dialog(b, mode, x, y, f"{title} — {mode}", 640, 340)
    dialog_header(b, dlg, title, "prod-postgres" if kind == "Table" else "orders · prod-postgres")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="vertical", pad=20, gap=10)

    def column(name, type_name, key):
        r = b.frame(body, f"column/{name}", sh="fill", sv="hug", layout="horizontal", gap=8, cross="center")
        field(b, r, "", name, w=150)
        field(b, r, "", f"{type_name}  ▾", w=160, mono=True)
        checkbox(b, r, "Key", key)
        checkbox(b, r, "Not Null", key)
        if kind == "Table":
            button(b, r, "Delete")

    if kind == "Table":
        field(b, body, "Table name", "refunds", w=260)
        b.text(body, "Columns", size=11.5, color="text_secondary")
        column("id", "bigint", True)
        column("reason", "text", False)
        button(b, body, "Add column")
    elif kind == "Column":
        column("note", "text", False)
    else:
        for label, value in (("Column", "coupon_id"), ("Reference table", "coupons"), ("Reference column", "id")):
            field(b, body, label, f"{value}  ▾", w=230)
    b.text(body, "The database changes only when you run the generated SQL.", size=11.5, color="text_muted")
    dialog_footer(b, dlg, left=(), right=(("Cancel", False), ("OK", True)))
    return outer


def er_diagram(b: B, mode, x, y, changes=0):
    """reference: light-05-er-diagram. The header of the selected table is orange, its relations are drawn stronger; the
    primary key has a compartment of its own. Dragging moves a table or the canvas, the wheel scrolls, Ctrl+wheel zooms at
    the pointer, a click on the percentage goes back to 100%. "Generate SQL" and "Revert" are on with pending changes, whose
    number is shown at the right; changed tables have a header in the colour of changed cells."""
    root, body = shell(b, None, f"ER diagram — shop.public — {mode}", mode, x, y, pending=0, manual=False)
    navigator(b, body)
    center = b.frame(body, "Editor area", sh="fill", sv="fill", layout="vertical", fill="editor_bg")
    tabs_strip(b, center, [("Script-1.sql", False, "file"), ("shop.public", True, "schema", "ER diagram")],
               name="Editor tabs")
    canvas = b.frame(center, "canvas", sh="fill", sv="fill", fill="editor_bg")
    tb = b.frame(center, "diagram toolbar", sh="fill", h=33, fill="app_bg", stroke="section_border", sides="t",
                 layout="horizontal", pad=[0, 10, 0, 6], gap=12, cross="center")
    for ic, label, on in (("refresh", "Refresh", True), ("save", "Generate SQL", changes), ("undo", "Revert", changes),
                          ("schema", "Auto layout", True)):
        b.icon(tb, ic, color="accent" if on else "icon_secondary")
        b.text(tb, label, size=13, color="text" if on else "text_muted")
    zoom = b.frame(tb, "zoom", w=64, h=26, fill="input_bg", stroke="input_border", radius="r", layout="horizontal",
                   main="center", cross="center")
    b.text(zoom, "100%", size=13)
    b.icon(tb, "plus", color="accent")
    b.icon(tb, "minus", color="accent")
    b.frame(tb, "spacer", h=1, sh="fill")
    b.text(tb, (f"{changes} changes · " if changes else "") + "10 objects · 9 relations", size=12, color="text_secondary")
    TW, HEAD, ROW = 200, 24, 20
    pos = {}
    for name, (tx, ty, cols) in ER_TABLES.items():
        pos[name] = (tx, ty, HEAD + 8 + ROW * len(cols))
    for a, c in ER_LINKS:
        ax, ay, ah = pos[a]
        cx, cy, ch = pos[c]
        x1, y1 = (ax, ay + 50) if ax > cx else (ax + TW, ay + 50)
        x2, y2 = (cx + TW, cy + 17) if ax > cx else (cx, cy + 17)
        if ax == cx:
            x1, y1, x2, y2 = ax + 40, ay, cx + 40, cy + ch
        mx = (x1 + x2) / 2
        path = f"M{x1} {y1} H{mx} V{y2} H{x2}"  # right angles
        active = "orders" in (a, c)
        b.cmd("node.create", {"type": "vector", "name": f"{a}→{c}", "path": path, "x": 0,
                              "y": 0, "parent": {"$ref": canvas}, "select": False,
                              "props": {"fill": "none", "stroke": {"$var": "er_border" if active else "er_line"},
                                        "strokeWeight": 2 if active else 1}})
        b.ellipse(canvas, 9, "er_border" if active else "er_dot", x=x1 - 4, y=y1 - 4, name="relation end")
    for name, (tx, ty, cols) in ER_TABLES.items():
        sel = name == "orders"
        t = b.frame(canvas, f"table/{name}", w=TW, x=tx, y=ty, fill="er_body", stroke="er_border", layout="vertical", sv="hug")
        b.cmd("node.set", {"ids": [{"$ref": t}], "props": {"strokeWeight": 2}})
        edited = changes and name == "payments"
        ink = "text" if edited else "er_head_text"
        hd = b.frame(t, "hd", sh="fill", h=HEAD, stroke="er_border", sides="b",
                     fill="er_head_main" if sel else "pending" if edited else "er_head",
                     layout="horizontal", pad=[0, 10, 0, 10], gap=6, main="center", cross="center")
        b.icon(hd, "table", color=ink if sel else "icon_table", size=14)
        b.text(hd, name, size=12, color=ink)
        for group in ([c for c in cols if "PK" in c.split()], [c for c in cols if "PK" not in c.split()]):
            keys = bool(group) and "PK" in group[0].split()
            part = b.frame(t, "key" if keys else "columns", sh="fill", sv="hug", layout="vertical", pad=[2, 0, 2, 0],
                           stroke="er_border" if keys else None, sides="b" if keys else None)
            for c in group:
                parts = c.split()
                r = b.frame(part, parts[0], sh="fill", h=ROW, layout="horizontal", pad=[0, 6, 0, 4], gap=4, cross="center")
                type_mark(b, r, parts[1], keys)
                b.text(r, parts[0], size=12, weight=W_SEMI if keys else W_REG)
    finish(b, root, left=("prod-postgres", "shop.public", "Selected: orders · 7 columns · 3 FKs"),
           items_right=("RBeaver 0.1.0",))
    return root


SHORTCUTS = [
    ("SQL Editor", "Execute SQL statement", "Ctrl+Enter", False),
    ("SQL Editor", "Execute SQL script", "Alt+X", False),
    ("SQL Editor", "Execute in new tab", "Ctrl+\\", False),
    ("SQL Editor", "Explain execution plan", "Ctrl+Shift+E", False),
    ("SQL Editor", "Cancel running query", "Ctrl+Shift+Backspace", False),
    ("SQL Editor", "Content assist (autocomplete)", "Ctrl+Space", False),
    ("SQL Editor", "Format SQL", "Ctrl+Shift+F", True),
    ("SQL Editor", "Toggle line comment", "Ctrl+/", False),
    ("SQL Editor", "New SQL script", "Ctrl+]", False),
    ("SQL Editor", "Open SQL console", "Ctrl+Alt+Enter", False),
    ("Navigator", "Search objects", "Ctrl+Shift+F", True),
    ("Navigator", "Rename", "F2", False),
    ("Navigator", "Refresh", "F5", False),
    ("Data Grid", "Save changes", "Ctrl+S", False),
    ("Data Grid", "Add row", "Alt+Insert", False),
    ("Data Grid", "Delete row", "Alt+Delete", False),
    ("Data Grid", "Edit cell / value panel", "Shift+Enter", False),
    ("Transactions", "Commit", "Ctrl+Alt+Shift+C", False),
    ("Transactions", "Rollback", "Ctrl+Alt+Shift+R", False),
    ("Transactions", "Switch Auto / Manual", "Ctrl+Alt+T", False),
]


PREFS = {
    "General": (("check", "Automatic updates check"), ("note", "Asks GitHub once a day whether there is a newer release."),
                ("check", "Show splash screen")),
    "AI": (("note", "The assistant writes, explains and fixes queries. It is off until you set it up."), ("button", "AI settings…")),
    "Connections": (("Team connections:", "File shared with your team"),),
    "Data Editor": (("ResultSet fetch size:", "200"), ("Hide sensitive columns:", "On production connections  ▾")),
    "SQL Editor": (("Editor and grid font size:", "13.5 px"),),
    "Appearance": (("Theme:", "Light  ▾"), ("UI font size:", "13.5 px")),
    "Confirmations": (("check", "Confirm dangerous queries"),),
    "Keys": (),
}


def preferences(b: B, mode, x, y, page="Appearance"):
    """references: light-10-preferences, light-11-preferences-appearance, light-12-preferences-keys. The tree has the pages
    RBeaver has settings for, by DBeaver's names. Changes wait in the dialog until "Apply"; "Cancel" drops them. AI and Keys
    have no "Restore Defaults" / "Apply": AI opens its own dialog, the key bindings can't be changed yet."""
    outer, dlg = scrim_dialog(b, mode, x, y, f"Preferences — {page} — {mode}", 900, 600)
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="horizontal")
    nav = b.frame(body, "pages", w=190, sv="fill", fill="panel", stroke="border", sides="r", layout="vertical",
                  pad=[8, 0, 0, 0])
    flt = b.frame(nav, "filter", w=174, h=28, fill="input_bg", stroke="border", radius="r", layout="horizontal",
                  pad=[0, 8, 0, 8], cross="center")
    b.text(flt, "type filter text", size=13, color="text_muted")
    for p, depth in [("General", 0), ("AI", 0), ("Connections", 0), ("▾ Editors", 0), ("Data Editor", 1), ("SQL Editor", 1),
                     ("▾ User Interface", 0), ("Appearance", 1), ("Confirmations", 1), ("Keys", 1)]:
        r = b.frame(nav, p, h=25, sh="fill", fill="selection" if p == page else None, layout="horizontal",
                    pad=[0, 8, 0, 22 + 16 * depth], cross="center")
        b.text(r, p, size=13)
    main = b.frame(body, "content", sh="fill", sv="fill", layout="vertical", pad=14, gap=8)
    b.text(main, page, size=14, weight=W_SEMI)
    b.frame(main, "separator", sh="fill", h=1, fill="border")
    for label, value in PREFS[page]:
        if label == "check":
            checkbox(b, main, value, True)
        elif label == "note":
            b.text(main, value, size=12, color="text_secondary")
        elif label == "button":
            button(b, main, value)
        else:
            r = b.frame(main, label, sh="fill", h=28, layout="horizontal", cross="center")
            c = b.frame(r, "label", w=190, h=28, layout="horizontal", cross="center")
            b.text(c, label, size=13)
            field(b, r, "", value, w=220)
    if page == "Keys":
        b.text(main, "Scheme: DBeaver", size=13)
        field(b, main, "", "type filter text", placeholder=True)
        for cat, cmd, keys, _ in [("Category", "Command", "Binding", False)] + list(SHORTCUTS[:15]):
            r = b.frame(main, cmd, sh="fill", h=25, layout="horizontal", cross="center")
            for v, w in ((cmd, 300), (keys, 200), (cat, 150)):
                c = b.frame(r, v, w=w, h=25, layout="horizontal", cross="center")
                b.text(c, v, size=13, color="text_secondary" if cmd == "Command" else "text")
    b.frame(main, "spacer", sh="fill", sv="fill")
    if page not in ("AI", "Keys"):
        r = b.frame(main, "page buttons", sh="fill", h=28, layout="horizontal", gap=8, main="max")
        button(b, r, "Restore Defaults")
        button(b, r, "Apply")
    dialog_footer(b, dlg, left=(), right=(("Cancel", False), ("Apply and Close", True)))
    return outer


def welcome(b: B, mode, x, y):
    root, body = shell(b, None, f"Welcome — {mode}", mode, x, y, title="RBeaver", pending=0, manual=False)
    nav = b.frame(body, "Database Navigator", w=300, sv="fill", fill="panel", stroke="border", sides="r",
                  layout="vertical")
    panel_header(b, nav, "Database Navigator")
    empty = b.frame(nav, "empty", sh="fill", sv="fill", layout="vertical", pad=24, gap=10, main="center",
                    cross="center")
    b.icon(empty, "database", color="text_muted")
    b.text(empty, "No connections yet", size=13, weight=W_SEMI)
    b.text(empty, "Create one, or import from DBeaver.", size=12, color="text_secondary", align="center")
    center = b.frame(body, "Welcome", sh="fill", sv="fill", fill="editor_bg", layout="vertical", main="center",
                     cross="center", gap=28)
    hero = b.frame(center, "hero", sv="hug", sh="hug", layout="vertical", gap=10, cross="center")
    logo = b.frame(hero, "logo", w=72, h=72, fill="accent", radius=16, layout="horizontal", main="center",
                   cross="center")
    b.icon(logo, "database", color="on_accent")
    b.text(hero, "Welcome to RBeaver", size=26, weight=W_SEMI)
    b.text(hero, "A fast, native database client. Your DBeaver muscle memory works here.", size=14,
           color="text_secondary")
    acts = b.frame(center, "actions", sh="hug", sv="hug", layout="horizontal", gap=14)
    for ic, t, d, k, prim in (("plus", "New connection", "Postgres, MySQL, SQLite…", "Ctrl+Shift+N", True),
                              ("file", "Open SQL script", "Edit a .sql file", "Ctrl+O", False),
                              ("link", "Import from DBeaver", "data-sources.json", "", False)):
        c = b.frame(acts, t, w=240, sv="hug", fill="selection" if prim else "elevated",
                    stroke="focus" if prim else "border", radius=6, layout="vertical", pad=16, gap=6)
        b.icon(c, ic, color="accent")
        b.text(c, t, size=14, weight=W_SEMI)
        b.text(c, d, size=12, color="text_secondary")
        if k:
            b.text(c, k, size=11, mono=True, color="text_muted")
    tips = b.frame(center, "shortcuts", w=740, sv="hug", fill="panel", stroke="border", radius=6,
                   layout="vertical", pad=16, gap=8)
    b.text(tips, "Familiar shortcuts", size=12, weight=W_SEMI, color="accent", upper=True, spacing=0.6)
    grid = b.frame(tips, "grid", sh="fill", sv="hug", layout="horizontal", wrap=True, gap=8)
    b.cmd("node.set", {"ids": [{"$ref": grid}], "props": {"crossGap": 8}})
    for cat, cmd, keys, _ in SHORTCUTS[:8]:
        r = b.frame(grid, cmd, w=346, h=26, layout="horizontal", gap=8, cross="center")
        b.text(r, cmd, size=12.5, sh="fill")
        kc = b.frame(r, keys, h=20, fill="elevated", stroke="border", radius=3, layout="horizontal",
                     pad=[0, 6, 0, 6], cross="center", sh="hug")
        b.text(kc, keys, size=11, mono=True, weight=W_MED)
    finish(b, root, left=("No active connection",), items_right=("RBeaver 0.1.0",))
    return root


# ----------------------------------------------------------------------------- design system page
def design_system(b: B, tokens):
    root = b.frame(None, "Design tokens", w=1600, x=0, y=0, fill="#FFFFFF", layout="vertical", pad=48, gap=28, sv="hug")
    b.text(root, "RBeaver — design tokens", size=36, weight=W_BOLD, color="#1E2327")
    b.text(root, f"Variables collection “RBeaver” · modes {' / '.join(ALL_MODES)} · generated from docs/VISION.md",
           size=15, color="#5E6772")
    cols = b.frame(root, "modes", sh="fill", sv="hug", layout="horizontal", gap=24)
    for m in ALL_MODES:
        col = b.frame(cols, f"mode/{m}", sh="fill", sv="hug", fill="app_bg", stroke="border", radius=8,
                      layout="vertical", pad=20, gap=4)
        b.set_mode(col, m)
        b.text(col, m, size=20, weight=W_BOLD)
        b.frame(col, "sp", h=8, sh="fill")
        for key in tokens:
            if key == "radius":
                continue
            r = b.frame(col, key, sh="fill", h=26, layout="horizontal", gap=10, cross="center")
            sw = b.frame(r, "swatch", w=36, h=20, fill=key, stroke="border", radius=4)
            b.text(r, key, size=12, mono=True, sh="fill")
            b.text(r, tokens[key][m], size=11.5, mono=True, color="text_muted")
    ty = b.frame(root, "Typography", sh="fill", sv="hug", fill="#F4F5F6", radius=8, layout="vertical", pad=24, gap=12)
    b.text(ty, "Typography", size=20, weight=W_BOLD, color="#1E2327")
    for txt, size, wt, mono in (("UI title — Inter 16 Semi Bold", 16, W_SEMI, False),
                                ("UI body — Inter 13 Regular · menus, labels, tree", 13, W_REG, False),
                                ("UI small — Inter 11.5 · status bar, meta", 11.5, W_REG, False),
                                ("SELECT id, total FROM orders WHERE status = 'shipped';  — JetBrains Mono 13", 13,
                                 W_REG, True)):
        b.text(ty, txt, size=size, weight=wt, mono=mono, color="#1E2327")
    dn = b.frame(root, "Density", sh="fill", sv="hug", fill="#F4F5F6", radius=8, layout="vertical", pad=24, gap=8)
    b.text(dn, "Density & shape", size=20, weight=W_BOLD, color="#1E2327")
    for t in ("4 px grid · 1 px hairline borders · radius 4 (Classic 0)",
              "Rows 24–26 px · toolbar 40 · menu 26 · status 24 · panel headers 30",
              "Navigator 300 px · side panel 300 px · editor tabs 32 · result tabs 30"):
        b.text(dn, t, size=13, color="#1E2327")
    eng = b.frame(dn, "engines", sh="fill", sv="hug", layout="horizontal", gap=12)
    for k in ENGINES:
        engine_badge(b, eng, k, size=36)
    return root


# ----------------------------------------------------------------------------- main
# ============================================================================ DBeaver workspace (exact copy)
# Every coordinate below is measured from design/reference/dbeaver-26.3-linux/{light,dark}-01-sql-editor.png
# (1920×1080). The app's layout code (workbench.rs, editor.rs, grid.rs) uses the same numbers.

DBV_ICONS = {
    "grip": "M8 2.5 H8.1 M8 6 H8.1 M8 9.5 H8.1 M8 13 H8.1",
    "kebab": "M8 3.5 H8.1 M8 8 H8.1 M8 12.5 H8.1",
    "plug": "M6 2 V5.5 M10 2 V5.5 M4 5.5 H12 V8 L10 11 H6 L4 8 Z M8 11 V14.5",
    "disconnect": "M6 2 V5.5 M10 2 V5.5 M4 5.5 H12 V8 L10 11 H6 L4 8 Z M8 11 V14.5 M2 14 L14 2",
    "reconnect": "M3 7 A5 5 0 0 1 12.3 5 M12.6 2.6 V5.4 H9.8 M13 9 A5 5 0 0 1 3.7 11 M3.4 13.4 V10.6 H6.2",
    "ai": "M1.5 13 L5 3 L8.5 13 M2.9 9.5 H7.1 M12 3 V13 M10.5 3 H13.5 M10.5 13 H13.5",
    "scroll": "M4 2 H12.5 V12 L10.5 14 H3 L4 12.5 Z M6.5 5.5 H10.5 M6.5 8 H10.5 M6.5 10.5 H9",
    "commit": "M4.5 11.5 C2 11.5 1.5 8 3.8 7.2 C4.5 4.5 8 3.2 10.5 5 C13 5 14.5 8 13 10.5 M8 14 V8.5 M6 10.5 L8 8.5 L10 10.5",
    "rollback": "M3.5 2 H9.5 L12.5 5 V14 H3.5 Z M6 8 H10 V11.5 M7.5 6.5 L6 8 L7.5 9.5",
    "txmode": "M2 3 H10 M6 3 V13 M11 7 H14.5 M11 10 H14.5 M11 13 H14.5",
    "gauge": "M2 11 A6 6 0 0 1 14 11 Z M8 11 L11 6.5",
    "tasks": "M2.5 2.5 H7 V7 H2.5 Z M9 2.5 H13.5 V7 H9 Z M2.5 9 H13.5 V13.5 H2.5 Z",
    "txlog": "M2.5 8 A5.5 5.5 0 1 1 4.2 12 M1.2 6.4 L2.5 8.2 L4.3 6.8 M8 5.2 V8.4 L10.4 9.8",
    "minimize": "M3 7.5 H13",
    "maximize": "M3 3.5 H13 V13 H3 Z M3 5.5 H13",
    "link2": "M2.5 6 H12.5 M10 3.5 L12.5 6 L10 8.5 M13.5 10.5 H3.5 M6 8 L3.5 10.5 L6 13",
    "collapse_all": "M2.5 6 H13.5 M2.5 9.5 H13.5 M4.5 12 H11.5",
    "grid": "M2 2.5 H14 V13.5 H2 Z M2 6.2 H14 M2 9.8 H14 M6 2.5 V13.5 M10 2.5 V13.5",
    "textview": "M5 2.5 H11 M8 2.5 V13.5 M5 13.5 H11",
    "record": "M2 2.5 H14 V13.5 H2 Z M4 5.5 H7 M9 5.5 H12 M4 8 H7 M9 8 H12 M4 10.5 H7 M9 10.5 H12",
    "panels": "M2 2.5 H14 V13.5 H2 Z M10 2.5 V13.5",
    "row_edit": "M2 4 H10 M2 7.5 H7 M2 11 H5 M7.5 13.5 L8 11 L12.5 6.5 L14.5 8.5 L10 13 Z",
    "row_add": "M2 4 H14 M2 7.5 H9 M12 8 V14 M9 11 H15",
    "row_copy": "M2 2 H10 V7 H2 Z M6 9 H14 V14 H6 Z",
    "row_del": "M2 4 H14 M2 7.5 H8 M9.5 8.5 L14.5 13.5 M14.5 8.5 L9.5 13.5",
    "first": "M4 3.5 V12.5 M11.5 3.5 L7 8 L11.5 12.5",
    "prev": "M10.5 3.5 L6 8 L10.5 12.5",
    "next": "M5.5 3.5 L10 8 L5.5 12.5",
    "last": "M12 3.5 V12.5 M4.5 3.5 L9 8 L4.5 12.5",
    "export": "M8 11 V2.5 M5 5.5 L8 2.5 L11 5.5 M3 9 V13.5 H13 V9",
    "fetch_all": "M3 2.5 H13 M8 5 V13.5 M4.5 10 L8 13.5 L11.5 10",
    "expand": "M2.5 6 V2.5 H6 M10 2.5 H13.5 V6 M13.5 10 V13.5 H10 M6 13.5 H2.5 V10",
    "attach": "M10.5 5 V11.5 A2.5 2.5 0 0 1 5.5 11.5 V3.8 A1.5 1.5 0 0 1 8.5 4 V11",
    "send": "M2 2.5 L14.5 8 L2 13.5 L4.5 8 Z M4.5 8 H9",
    "chat_new": "M2.5 2.5 H3.5 M5 2.5 H6 M7.5 2.5 H8.5 M10 2.5 H11 M12.5 2.5 H13.5 V3.5 M13.5 5 V6 M13.5 7.5 V8.5 M5.5 5.5 H10.5 V10.5 H5.5 Z",
    "play_add": "M3 2.5 L10.5 7 L3 11.5 Z M12 10 V15 M9.5 12.5 H14.5",
    "problems": "M3 2 H9 L12 5 V9.5 M3 2 V14 H8.5 M9.5 10 H14.5 V15 H9.5 Z",
    "format": "M3.5 2 H9.5 L12.5 5 V14 H3.5 Z M6.5 7 L5.5 8.5 V10.5 L6.5 12 M9.5 7 L10.5 8.5 V10.5 L9.5 12",
    "outline": "M2 2.5 H5.5 V6 H2 Z M7.5 4.2 H14 M2 9.5 H5.5 V13 H2 Z M7.5 9.5 H14 M7.5 12.5 H12",
    "folder_f": "M1.5 3.5 H6 L7.5 5 H14.5 V13 H1.5 Z",
    "bookmark": "M4 2 H12 V14 L8 10.5 L4 14 Z",
    "target": "M8 3 A5 5 0 1 1 7.99 3 Z",
}
ICONS.update(DBV_ICONS)

DBV_ROWS = [
    (10421, 296, "cancelled", "0", "USD", "2026-11-01 06:50:42"), (10422, 372, "pending", "1,933.4", "GBP", "2026-11-01 06:16:53"),
    (10423, 5, "refunded", "1,182.23", "EUR", "2026-11-01 12:56:32"), (10424, 250, "cancelled", "0", "USD", "2026-11-01 00:47:44"),
    (10425, 381, "pending", "1,329.03", "EUR", "2026-11-01 05:34:22"), (10426, 81, "delivered", "2,203.84", "EUR", "2026-11-01 20:06:08"),
    (10427, 107, "shipped", "630.96", "USD", "2026-11-01 05:56:44"), (10428, 54, "shipped", "1,251.93", "USD", "2026-11-01 13:24:33"),
    (10429, 188, "shipped", "440.66", "USD", "2026-11-01 00:05:25"), (10430, 92, "shipped", "3,125.46", "USD", "2026-11-01 01:38:28"),
    (10431, 247, "cancelled", "0", "EUR", "2026-11-01 23:19:29"), (10432, 385, "shipped", "532.44", "USD", "2026-11-01 00:24:12"),
    (10433, 97, "pending", "602.58", "CAD", "2026-11-01 08:05:43"), (10434, 367, "cancelled", "0", "USD", "2026-11-01 04:23:38"),
    (10435, 363, "shipped", "330.4", "USD", "2026-11-01 09:51:09"), (10436, 374, "pending", "361.07", "USD", "2026-11-01 10:01:19"),
]

# (text, role) runs per line; roles map to the semantic tokens the app uses (highlight.rs)
DBV_SQL = [
    [("-- Top customers by revenue", "syn_comment")],
    [("SELECT ", "kw"), ("o", "alias"), (".", "op"), ("customer_id", "col"), (", ", "op"), ("c", "alias"), (".", "op"), ("email", "col"),
     (", ", "op"), ("count", "fn"), ("(*) ", "op"), ("AS ", "kw"), ("orders", "derived"), (", ", "op"), ("round", "fn"), ("(", "op"),
     ("sum", "fn"), ("(", "op"), ("o", "alias"), (".", "op"), ("total", "col"), ("), ", "op"), ("2", "num"), (") ", "op"), ("AS ", "kw"),
     ("revenue", "derived")],
    [("FROM ", "kw"), ("orders ", "table"), ("o ", "alias"), ("JOIN ", "kw"), ("customers ", "table"), ("c ", "alias"), ("ON ", "kw"),
     ("c", "alias"), (".", "op"), ("id", "col"), (" = ", "op"), ("o", "alias"), (".", "op"), ("customer_id", "col")],
    [("WHERE ", "kw"), ("o", "alias"), (".", "op"), ("status", "col"), (" <> ", "op"), ("'cancelled'", "str")],
    [("GROUP BY ", "kw"), ("o", "alias"), (".", "op"), ("customer_id", "col"), (", ", "op"), ("c", "alias"), (".", "op"), ("email ", "col"),
     ("ORDER BY ", "kw"), ("revenue ", "derived"), ("DESC LIMIT ", "kw"), ("200", "num"), (";", "op")],
    [],
    [("SELECT ", "kw"), ("* ", "op"), ("FROM ", "kw"), ("orders ", "table"), ("o ", "alias"), ("WHERE ", "kw"), ("o", "alias"), (".", "op"),
     ("created_at", "col"), (" >= ", "op"), ("'2026-11-01' ", "str"), ("ORDER BY ", "kw"), ("o", "alias"), (".", "op"), ("id", "col"), (";", "op")],
]
DBV_ROLE = {"kw": ("syn_keyword", W_BOLD, False), "fn": ("syn_function", W_BOLD, False), "alias": ("syn_table", W_REG, True),
            "table": ("syn_table", W_REG, False), "col": ("syn_column", W_REG, False), "derived": ("syn_column", W_REG, True),
            "op": ("syn_ident", W_REG, False), "num": ("syn_number", W_REG, False), "str": ("syn_string", W_REG, False),
            "syn_comment": ("syn_comment", W_REG, False)}

UI = 13.33  # GTK "Sans 10"
CHAR = 8.0  # Noto Sans Mono advance at 13.33 px


def dbv_t(b, parent, s, x, y_center, size=UI, color="text", weight=W_REG, mono=False, italic=False, name=None):
    """Text whose vertical centre sits at y_center (Noto's line box ≈ 1.36 × size)."""
    return b.text(parent, s, size=size, color=color, weight=weight, mono=mono, italic=italic, x=x,
                  y=round(y_center - size * 0.68), name=name)


def dbv_icon(b, parent, name, x, y, color="accent", size=16, filled=False):
    box = b.icon(parent, name, color=color, size=size, filled=filled)
    b.cmd("node.set", {"ids": [{"$ref": box}], "props": {"x": x, "y": y}})
    return box


def dbv_box(b, parent, name, x, y, w, h, fill=None, stroke=None):
    return b.frame(parent, name, w=w, h=h, x=x, y=y, fill=fill, stroke=stroke)


def dbv_stack_header(b, parent, x, y, w, tabs, focused=False, editor=False, tools=()):
    """DBeaver view/editor stack header: tabs (icon, title, ✕), view toolbar, minimise / maximise."""
    hd = dbv_box(b, parent, "Stack header", x, y, w, 33, fill="app_bg")
    b.rect(hd, w, 1, "border", x=0, y=32, name="keyline")
    tx = 1
    for i, (icon, title, close) in enumerate(tabs):
        tw = 30 + len(title) * 7.6 + (22 if close else 10)
        if i == 0:
            tab = dbv_box(b, hd, f"Tab — {title}", tx, 1, round(tw), 31, fill="tab_active")
            b.rect(tab, 1, 31, "border", x=round(tw) - 1, y=0)
            hl = "focus" if focused else "tab_highlight_inactive"
            b.rect(tab, round(tw), 2, hl, x=0, y=0 if editor else 29, name="selected highlight")
        else:
            tab = dbv_box(b, hd, f"Tab — {title}", tx, 1, round(tw), 31)
        dbv_icon(b, tab, icon, 8, 8, "accent")
        dbv_t(b, tab, title, 30, 15.5)
        if close and i == 0:
            if editor:
                b.ellipse(tab, 7, "text", x=round(tw) - 16, y=12, name="unsaved dot")
            else:
                dbv_icon(b, tab, "close", round(tw) - 19, 9, "text", size=14)
        tx += round(tw)
    rx = w - 30
    for icon in ("maximize", "minimize") + tuple(tools):
        dbv_icon(b, hd, icon, rx, 9, "text" if icon in ("maximize", "minimize") else "accent", size=14)
        rx -= 27
    return hd


def dbv_menu_bar(b, root):
    mb = dbv_box(b, root, "Menu bar", 0, 0, 1920, 27, fill="menu_bg")
    for label, x in (("File", 8), ("Edit", 50), ("Navigate", 93), ("Search", 171), ("SQL Editor", 235), ("Database", 325),
                     ("Window", 407), ("Help", 480)):
        dbv_t(b, mb, label, x, 13.5)
        b.rect(mb, 8, 1, "text", x=x + (34 if label == "Search" else 0), y=21, name="mnemonic")


def dbv_toolbar(b, root):
    tb = dbv_box(b, root, "Main toolbar", 0, 27, 1920, 36, fill="toolbar_bg")
    items = [("grip", 2, None, "text_muted"), ("plug", 11, None, "accent"), ("chev_d", 32, None, "text"), ("plug", 69, None, "icon_secondary"),
             ("reconnect", 95, None, "accent"), ("disconnect", 121, None, "danger"), ("ai", 163, None, "accent"), ("chev_d", 186, None, "text"),
             ("scroll", 218, "SQL", "accent"), ("chev_d", 284, None, "text"), ("commit", 308, "Commit", "icon_secondary"),
             ("chev_d", 401, None, "text_muted"), ("rollback", 421, "Rollback", "icon_secondary"), ("chev_d", 517, None, "text_muted"),
             ("txmode", 541, None, "icon_secondary"), ("chev_d", 563, None, "text"), ("gauge", 591, None, "accent"), ("chev_d", 613, None, "text"),
             ("tasks", 635, None, "accent"), ("chev_d", 658, None, "text"), ("txlog", 774, None, "accent"), ("chev_d", 796, None, "text"),
             ("lock", 818, None, "accent"), ("database", 846, "demo-shop.sqlite", "engine_sqlite"), ("chev_d", 1010, None, "text"),
             ("search", 1038, None, "accent"), ("chev_d", 1060, None, "text"), ("search", 1774, None, "icon")]
    for icon, x, label, color in items:
        dbv_icon(b, tb, icon, x, 10, color, size=16 if icon != "chev_d" else 12)
        if label:
            dbv_t(b, tb, label, x + 28, 18, color="text_muted" if label in ("Commit", "Rollback") else "text")
    upd = dbv_box(b, tb, "Update (only while a new release waits)", 1812, 3, 108, 30, fill="grid_row_selected")
    dbv_icon(b, upd, "download", 1, 7, "accent")
    dbv_t(b, upd, "Update", 29, 15)
    dbv_icon(b, upd, "chev_d", 92, 9, "text", size=12)
    auto = dbv_box(b, tb, "Commit mode", 680, 4, 88, 28, fill="input_bg", stroke="input_border")
    dbv_t(b, auto, "Auto", 28, 14)


def dbv_status_bar(b, root):
    sb = dbv_box(b, root, "Status line", 0, 1048, 1920, 32, fill="status_bg")
    b.rect(sb, 1920, 1, "border", x=0, y=0)
    for label, x in (("IST", 1517), ("en_US", 1551), ("Writable", 1606), ("Smart Insert", 1726), ("7 : 73 : 336", 1866)):
        pass
    segs = [("IST", 1510, 34), ("en_US", 1544, 56), ("Writable", 1600, 120), ("Smart Insert", 1720, 140), ("7 : 73 : 336", 1860, 140)]
    x0 = 780
    for label, _, w in [("IST", 0, 34), ("en_US", 0, 56), ("Writable", 0, 150), ("Smart Insert", 0, 140), ("7 : 73 : 336", 0, 140),
                        ("Sel: 0 | 0", 0, 140)]:
        b.rect(sb, 1, 24, "border", x=x0, y=4)
        dbv_t(b, sb, label, x0 + 10, 16, color="status_text")
        x0 += w
    b.rect(sb, 1, 24, "border", x=x0, y=4)


def dbv_tree_row(b, parent, y, depth, label, icon, icon_color, chevron=None, selected=False, check=False):
    row = dbv_box(b, parent, f"Row — {label}", 1, y, 477, 25, fill="tree_selection" if selected else None)
    x = 3 + depth * 18
    fg = "tree_selection_text" if selected else "text"
    if chevron:
        dbv_icon(b, row, "chev_d" if chevron == "open" else "chev_r", x + 2, 6, fg, size=12)
    x += 18
    dbv_icon(b, row, icon, x, 4, icon_color, filled=icon in ("folder_f",))
    if check:
        dbv_icon(b, row, "check", x + 7, 11, "success", size=10)
    dbv_t(b, row, label, x + 18, 12.5, color=fg)


def dbv_connections(b, root, mode):
    st = dbv_box(b, root, "Connections | Projects", 0, 64, 480, 689, fill="panel", stroke="border")
    dbv_stack_header(b, st, 0, 0, 480, [("database", "Connections", True), ("panels", "Projects", False)],
                     tools=("kebab", "link2", "collapse_all"))
    flt = dbv_box(b, st, "Filter", 2, 35, 398, 28, fill="input_bg", stroke="input_border")
    dbv_t(b, flt, "Filter connections by name", 14, 14, color="text_muted")
    dbv_icon(b, st, "plug", 412, 41, "accent")
    dbv_icon(b, st, "filter", 438, 41, "accent")
    dbv_icon(b, st, "chev_d", 460, 43, "text", size=12)
    rows = [(0, "demo-shop.sqlite", "database", "engine_sqlite", "open", True, True)] + \
           [(1, "Tables", "folder_f", "icon_folder", "open", False, False)] + \
           [(2, n, "table", "icon_table", "closed", False, False) for n in ("categories", "customers", "order_items", "orders", "products")] + \
           [(1, n, "folder_f", "icon_folder", "closed", False, False) for n in ("Views", "Indexes", "Sequences", "Table Triggers", "Data Types")]
    for i, (depth, label, icon, color, chev, sel, check) in enumerate(rows):
        dbv_tree_row(b, st, 65 + i * 25, depth, label, icon, color, chev, sel, check)


def dbv_files(b, root):
    st = dbv_box(b, root, "Files", 0, 757, 480, 291, fill="panel", stroke="border")
    dbv_stack_header(b, st, 0, 0, 480, [("panels", "Files", True)], tools=("link2", "plus", "collapse_all", "gear"))
    hdr = dbv_box(b, st, "Columns", 1, 33, 478, 32, fill="panel")
    b.rect(hdr, 478, 1, "border", x=0, y=31)
    b.rect(hdr, 1, 32, "border", x=211, y=0)
    dbv_t(b, hdr, "Name", 4, 16, color="text_secondary")
    dbv_t(b, hdr, "DataSource", 216, 16, color="text_secondary")
    for i, label in enumerate(("Bookmarks", "Dashboards", "Diagrams", "Scripts")):
        dbv_tree_row(b, st, 66 + i * 25, 0, label, "folder_f", "icon_folder", "closed")


def dbv_editor(b, root):
    st = dbv_box(b, root, "Editor stack", 484, 64, 1003, 984, fill="panel", stroke="border")
    dbv_stack_header(b, st, 0, 0, 1003, [("scroll", "<demo-shop.sqlite> Script", True)], focused=True, editor=True)
    side = dbv_box(b, st, "SQL editor side toolbar", 1, 33, 34, 478, fill="editor_chrome")
    for i, (icon, color) in enumerate((("play", "icon_function"), ("play_add", "icon_function"), ("scroll", "accent"), ("plan", "icon_secondary"),
                                       ("ai", "accent"), ("terminal", "accent"))):
        dbv_icon(b, side, icon, 9, 10 + i * 27, color, filled=icon == "play")
    for i, icon in enumerate(("outline", "format", "problems", "export")):
        dbv_icon(b, side, icon, 9, 452 - i * 27, "accent")
    dbv_icon(b, side, "gear", 9, 452 - 5 * 27, "accent")
    ed = dbv_box(b, st, "SQL editor", 35, 33, 967, 478, fill="editor_bg")
    b.rect(ed, 8, 5 * 19, "stmt_bar", x=12, y=6, name="statement bar")
    b.rect(ed, 8, 19, "stmt_bar", x=12, y=6 + 6 * 19, name="statement bar")
    dbv_icon(b, ed, "minimize", 31, 8, "fold_marker", size=12)
    b.rect(ed, 967, 19, "current_line", x=0, y=6 + 6 * 19, name="current line")
    for li, runs in enumerate(DBV_SQL):
        x = 45
        for text, role in runs:
            color, weight, italic = DBV_ROLE[role]
            b.text(ed, text.replace(" ", " "), size=UI, mono=True, color=color, weight=weight, italic=italic, x=round(x),
                   y=6 + li * 19 + 1)
            x += len(text) * CHAR
    dbv_results(b, st, 1, 511)


def dbv_results(b, parent, x, y):
    w = 1001
    res = dbv_box(b, parent, "Results", x, y, w, 472, fill="editor_chrome")
    tabs = dbv_box(b, res, "Result tabs", 0, 0, w, 28, fill="editor_chrome")
    t1 = dbv_box(b, tabs, "orders 1", 2, 1, 96, 27, fill="tab_active")
    b.rect(t1, 96, 2, "tab_highlight_inactive", x=0, y=25)
    dbv_icon(b, t1, "table", 6, 6, "accent", size=15)
    dbv_t(b, t1, "orders 1", 25, 13.5)
    dbv_icon(b, t1, "close", 78, 7, "text", size=13)
    flt = dbv_box(b, res, "Filter row", 0, 28, w, 27, fill="editor_chrome")
    b.rect(flt, w, 1, "border", x=0, y=0)
    dbv_icon(b, flt, "filter", 6, 7, "filter_sql", size=14)
    dbv_t(b, flt, "SELECT * FROM orders o WHERE o.cre…", 24, 13.5, size=12, color="filter_sql")
    dbv_icon(b, flt, "expand", 254, 7, "text_secondary", size=13)
    box = dbv_box(b, flt, "Filter expression", 270, 3, 500, 21, fill="filter_bg")
    dbv_t(b, box, "Enter a SQL expression to filter results (use Ctrl+Space)", 6, 10.5, size=12, color="text_muted")
    for i, (icon, color) in enumerate((("next", "text_secondary"), ("chev_d", "text_secondary"), ("close", "accent"), ("filter", "accent"),
                                       ("prev", "icon_secondary"), ("next", "icon_secondary"))):
        dbv_icon(b, flt, icon, 776 + i * 24, 6, color, size=14)
    dbv_icon(b, flt, "search", w - 26, 6, "accent", size=14)
    # vertical presentation tabs
    vt = dbv_box(b, res, "Presentations", 0, 55, 22, 365, fill="editor_chrome")
    g = dbv_box(b, vt, "Grid", 1, 4, 20, 58, fill="tab_active", stroke="border")
    dbv_icon(b, g, "grid", 3, 38, "accent", size=14)
    b.text(g, "Grid", size=UI, x=2, y=32, name="Grid (rotated)")
    dbv_icon(b, vt, "textview", 4, 102, "accent", size=14)
    dbv_icon(b, vt, "record", 4, 338, "accent", size=14)
    # grid
    grid = dbv_box(b, res, "Data grid", 22, 55, 640, 365, fill="editor_bg")
    cols = [("", 0, 34), ("id", "123", 90), ("customer_id", "123", 152), ("status", "AZ", 105), ("total", "123", 100),
            ("currency", "AZ", 95), ("created_at", "AZ", 64)]
    cx = 0
    hdr = dbv_box(b, grid, "Header", 0, 0, 640, 22, fill="grid_header")
    b.rect(hdr, 640, 1, "grid_rownum_sep", x=0, y=21)
    for i, (name, badge, cw) in enumerate(cols):
        cell = dbv_box(b, hdr, f"Header — {name or 'corner'}", cx, 0, cw, 21, fill="grid_header_selected" if name == "id" else "grid_header")
        b.rect(cell, 1, 21, "grid_rownum_sep" if i == 0 else "grid_line", x=cw - 1, y=0)
        if i == 0:
            dbv_icon(b, cell, "target", 12, 4, "success", size=12, filled=False)
        else:
            dbv_t(b, cell, badge, 6, 11, size=9, color="accent")
            dbv_t(b, cell, name, 24 if badge == "123" else 20, 11, size=12)
            dbv_icon(b, cell, "chev_d", cw - 18, 5, "accent", size=11)
        cx += cw
    for r, row in enumerate(DBV_ROWS):
        ry = 22 + r * 19
        sel = r == 0
        fill = "grid_row_selected" if sel else ("grid_alt" if r % 2 == 0 and r > 0 else None)
        rr = dbv_box(b, grid, f"Row {r + 1}", 0, ry, 640, 19, fill=fill)
        num = dbv_box(b, rr, "row number", 0, 0, 34, 19, fill="grid_rownum_selected" if sel else "grid_header")
        b.rect(num, 1, 19, "grid_rownum_sep", x=33, y=0)
        dbv_t(b, num, str(r + 1), 4, 9.5, size=12)
        values = [f"{row[0]:,}", str(row[1]), row[2], row[3], row[4], row[5]]
        cx = 34
        for ci, ((name, badge, cw), v) in enumerate(zip(cols[1:], values)):
            if sel and ci == 0:
                c = dbv_box(b, rr, "selected cell", cx, 0, cw, 19, fill="grid_cell_selected", stroke="text")
            b.rect(rr, 1, 19, "grid_line", x=cx + cw - 1, y=0)
            if name == "total":
                dbv_t(b, rr, v, cx + cw - 6 - len(v) * 6.6, 9.5, size=12)
            else:
                dbv_t(b, rr, v, cx + 4, 9.5, size=12)
            cx += cw
    # always there when the rows or columns don't fit; the vertical one stays at the right edge while columns scroll
    for name, bx, by, bw, bh, tw, th in (("vertical", 629, 22, 11, 332, 7, 60), ("horizontal", 0, 354, 629, 11, 330, 7)):
        track = dbv_box(b, grid, f"Scroll bar — {name}", bx, by, bw, bh, fill="scroll_track")
        b.rect(track, tw, th, "scroll_thumb", x=2, y=2, radius=4, name="thumb")
    # value panel + panels strip
    vp = dbv_box(b, res, "Value panel", 668, 55, 288, 365, fill="editor_chrome")
    vtab = dbv_box(b, vp, "Value tab", 0, 4, 85, 30, fill="tab_active", stroke="border")
    dbv_icon(b, vtab, "record", 6, 7, "accent", size=15)
    dbv_t(b, vtab, "Value", 26, 15)
    dbv_icon(b, vtab, "close", 66, 8, "text", size=13)
    dbv_icon(b, vp, "minimize", 264, 11, "text", size=14)
    dbv_icon(b, vp, "save", 6, 41, "success", size=15)
    dbv_t(b, vp, "Save", 28, 48)
    dbv_icon(b, vp, "chev_d", 68, 43, "text", size=11)
    body = dbv_box(b, vp, "Value", 0, 62, 282, 303, fill="editor_bg")
    dbv_t(b, body, "10421", 4, 10, size=12)
    ps = dbv_box(b, res, "Panels strip", w - 23, 55, 22, 365, fill="editor_chrome")
    pb = dbv_box(b, ps, "Panels", 1, 4, 20, 74, fill="tab_active", stroke="border")
    dbv_icon(b, pb, "panels", 3, 4, "accent", size=14)
    for i, icon in enumerate(("grid", "target", "gauge", "table", "record")):
        dbv_icon(b, ps, icon, 4, 90 + i * 22, "accent", size=14)
    # results toolbar + fetch status
    tb = dbv_box(b, res, "Results toolbar", 0, 420, w, 30, fill="editor_chrome")
    x = 4
    for icon, label, color, dd in (("refresh", "Refresh", "accent", True), ("check", "Save", "icon_secondary", True), ("close", "Cancel", "icon_secondary", False)):
        dbv_icon(b, tb, icon, x + 4, 7, color, size=15)
        dbv_t(b, tb, label, x + 26, 15, color="text" if label == "Refresh" else "text_muted")
        x += 26 + len(label) * 7.6 + (22 if dd else 6)
        if dd:
            dbv_icon(b, tb, "chev_d", x - 18, 9, "text", size=11)
    x += 8
    for icon in ("row_edit", "row_add", "row_copy", "row_del"):
        dbv_icon(b, tb, icon, x + 5, 7, "accent", size=15)
        x += 27
    x += 8
    for icon in ("first", "prev", "next", "last"):
        dbv_icon(b, tb, icon, x + 5, 7, "accent", size=15)
        x += 27
    x += 8
    dbv_icon(b, tb, "expand", x + 5, 7, "accent", size=15)
    x += 35
    dbv_icon(b, tb, "export", x + 4, 7, "accent", size=15)
    dbv_t(b, tb, "Export data", x + 26, 15)
    dbv_icon(b, tb, "chev_d", x + 110, 9, "text", size=11)
    x += 135
    dbv_icon(b, tb, "gear", x + 5, 7, "accent", size=15)
    fs = dbv_box(b, tb, "Fetch size", x + 30, 3, 72, 24, fill="input_bg", stroke="input_border")
    dbv_t(b, fs, "200", 8, 12)
    # a button ("Fetch all data"); greyed out once everything is fetched. Scrolling to the last row fetches the next page.
    dbv_icon(b, tb, "fetch_all", x + 110, 7, "accent", size=15)
    dbv_t(b, tb, "200+", x + 132, 15)
    stl = dbv_box(b, res, "Fetch status", 0, 450, w, 22, fill="editor_chrome")
    dbv_t(b, stl, "···", 8, 11, color="text_muted")
    dbv_t(b, stl, "200 row(s) fetched - 0.005s, on 2026-12-22 at 22:49:39", 32, 11, size=12)


def dbv_ai_chat(b, root):
    st = dbv_box(b, root, "AI Chat", 1490, 64, 430, 984, fill="panel", stroke="border")
    dbv_stack_header(b, st, 0, 0, 430, [("ai", "Chat", True)])
    c1 = dbv_box(b, st, "Connection", 6, 43, 358, 22)
    dbv_icon(b, c1, "database", 6, 3, "accent")
    dbv_t(b, c1, "demo-shop.sqlite", 30, 11, size=12)
    dbv_icon(b, c1, "chev_d", 340, 5, "text_secondary", size=12)
    for i, (icon, color) in enumerate((("kebab", "accent"), ("gear", "accent"))):
        bx = dbv_box(b, st, "button", 370 + i * 28, 42, 24, 24, fill="button_bg", stroke="input_border")
        dbv_icon(b, bx, icon, 5, 5, color, size=14)
    c2 = dbv_box(b, st, "Conversation", 6, 81, 382, 22)
    dbv_icon(b, c2, "chat_new", 6, 3, "accent")
    dbv_t(b, c2, "What is wrong?", 30, 11, size=12)
    dbv_icon(b, c2, "chev_d", 364, 5, "text_secondary", size=12)
    plus = dbv_box(b, st, "New", 396, 79, 26, 26, fill="button_bg", stroke="input_border")
    dbv_icon(b, plus, "plus", 6, 6, "success", size=14)
    b.rect(st, 418, 1, "border", x=6, y=115)
    b.rect(st, 418, 1, "border", x=6, y=910)
    # The conversation. Questions sit in a filled box, answers are plain text, their SQL is framed with two buttons.
    # Empty: "No AI profile configured" + "Set up AI assistant…", or once set up three starters for the current query
    # (Explain this query / Fix this query / Make this query faster). While an answer arrives: spinner + "Thinking…" /
    # "Writing…" below it, and the Send button is a red Stop. The prompt box grows with its text, up to six lines.
    q = dbv_box(b, st, "Question", 6, 124, 418, 32, fill="elevated")
    dbv_t(b, q, "What is wrong?", 8, 16, size=12)
    dbv_t(b, st, "The column is called name, not nmae:", 6, 176, size=12)
    a = dbv_box(b, st, "SQL", 6, 190, 418, 66, fill="input_bg", stroke="border")
    dbv_t(b, a, "SELECT name FROM customers;", 8, 16, size=12)
    for i, (label, bw) in enumerate((("Insert into editor", 108), ("Copy", 42))):
        bt = dbv_box(b, a, label, 8 + i * 114, 38, bw, 20, fill="button_bg", stroke="input_border")
        dbv_t(b, bt, label, 6, 10, size=12)
    ab = dbv_box(b, st, "Attach", 6, 918, 26, 30, fill="button_bg", stroke="input_border")
    dbv_icon(b, ab, "attach", 6, 7, "accent", size=14)
    inp = dbv_box(b, st, "Prompt", 38, 916, 354, 34, fill="input_bg", stroke="input_border")
    dbv_t(b, inp, "Press Ctrl+Enter to submit your query, press Enter to insert a new line", 8, 17, size=12, color="text_muted")
    sb = dbv_box(b, st, "Send", 398, 918, 26, 30, fill="button_bg", stroke="input_border")
    dbv_icon(b, sb, "send", 6, 7, "accent", size=14)
    # "Select AI profile" / "Select model" (greyed) until the assistant is set up
    dbv_t(b, st, "Claude", 6, 969, size=12)
    dbv_t(b, st, "Claude Opus 5.6", 70, 969, size=12)


def dbv_states(b, mode, x, y):
    """What the workspace's parts look like while they are used.
    Hover: rows of trees, toolbar buttons and tabs get "hover". Keyboard, in trees: up / down, left / right close and open,
    Enter opens. In the grid: arrows, Page Up / Down, Home / End (Ctrl: first / last row), Enter or F2 edits, Ctrl+C copies;
    the grid scrolls after the selected cell, which has a ring in the text colour.
    Messages: bottom right; one about something that worked goes away after 8 s (not while the pointer is on it), an error
    stays until it is dismissed."""
    root = b.frame(None, f"States — {mode}", w=1100, h=420, x=x, y=y, fill="app_bg")
    b.set_mode(root, mode)
    nav = dbv_box(b, root, "Connections — no match", 20, 20, 480, 160, fill="panel", stroke="border")
    flt = dbv_box(b, nav, "Filter", 2, 4, 398, 28, fill="input_bg", stroke="control_accent")
    dbv_t(b, flt, "invoices", 14, 14)
    dbv_icon(b, flt, "close", 376, 7, "icon", size=14)
    dbv_t(b, nav, "Nothing matches “invoices”", 150, 70, color="text_secondary")
    tree = dbv_box(b, root, "Tree — hover and selection", 20, 200, 480, 80, fill="panel", stroke="border")
    dbv_tree_row(b, tree, 2, 2, "customers", "table", "icon_table", "closed", selected=True)
    hover = dbv_box(b, tree, "hover", 1, 27, 477, 25, fill="hover")
    dbv_icon(b, hover, "table", 57, 4, "icon_table")
    dbv_t(b, hover, "orders", 75, 12.5)
    st = dbv_box(b, root, "Status line — the navigator has the keyboard", 20, 300, 480, 32, fill="status_bg", stroke="border")
    dbv_t(b, st, "Table: customers", 10, 16, color="status_text")
    for i, (icon, color, text) in enumerate((("check", "success", "Saved 3 row changes"),
                                             ("problems", "danger", "Couldn't save: the disk is full"))):
        m = dbv_box(b, root, f"Message — {text}", 540, 20 + i * 60, 340, 40, fill="elevated", stroke="section_border")
        b.rect(m, 3, 40, color, x=0, y=0, name="bar")
        dbv_icon(b, m, icon, 14, 12, color)
        dbv_t(b, m, text, 40, 20)
        dbv_icon(b, m, "close", 314, 13, "text_muted", size=14)
    return root


def dbv_workspace(b, mode, x, y):
    """The main window exactly as DBeaver 26.3 (reference: light-01 / dark-01)."""
    root = b.frame(None, f"Workspace — {mode}", w=1920, h=1080, x=x, y=y, fill="app_bg")
    b.set_mode(root, mode)
    dbv_menu_bar(b, root)
    dbv_toolbar(b, root)
    dbv_connections(b, root, mode)
    dbv_files(b, root)
    dbv_editor(b, root)
    dbv_ai_chat(b, root)
    dbv_status_bar(b, root)
    return root


def splash(b, tokens, x, y):
    """The splash window (600×300, borderless): DBeaver 25's layout with RBeaver's own artwork. Same geometry as
    crates/rbeaver-app/src/splash.rs."""
    root = b.frame(None, "Splash", w=600, h=300, x=x, y=y, fill="splash_from")
    rgb = lambda key: [int(tokens[key]["Light"][i:i + 2], 16) for i in (1, 3, 5)]
    c0, c1 = rgb("splash_from"), rgb("splash_to")
    for i in range(60):  # left → right gradient as strips
        c = [round(a + (z - a) * (i + 0.5) / 60) for a, z in zip(c0, c1)]
        b.rect(root, 10, 300, "#%02X%02X%02X" % tuple(c), x=i * 10, y=0, name="background")

    def iso(px, py, z=0.0):
        return 430 + (px - py) * 0.87, 30 + (px + py) * 0.5 - z

    def shape(points, name, fill=None, stroke=None):
        left, top = min(q[0] for q in points), min(q[1] for q in points)
        path = "M" + " L".join(f"{q[0] - left:.2f} {q[1] - top:.2f}" for q in points) + (" Z" if fill else "")
        props = {"fill": b.paint(fill), "stroke": b.paint(stroke)}
        if stroke:
            props["strokeWeight"] = 1.5
        b.cmd("node.create", {"type": "vector", "name": name, "path": path, "x": left, "y": top, "select": False,
                              "parent": {"$ref": root}, "props": props})

    def quad(px, py, w, h, z, fill, name):
        shape([iso(px, py, z), iso(px + w, py, z), iso(px + w, py + h, z), iso(px, py + h, z)], name, fill=fill)

    for pts in (((70, 45), (125, 45), (125, 20)), ((35, 80), (35, 150), (60, 150))):
        shape([iso(*q) for q in pts], "relation", stroke="splash_line")
    thick, w, row = 7, 84, 16
    for px, py, rows, head in ((0, 0, 4, "splash_title"), (120, -25, 3, "splash_line"), (60, 110, 4, "splash_title")):
        h = row * (rows + 1)
        shape([iso(px, py + h), iso(px + w, py + h), iso(px + w, py + h, thick), iso(px, py + h, thick)], "side", fill="splash_line")
        shape([iso(px + w, py), iso(px + w, py + h), iso(px + w, py + h, thick), iso(px + w, py, thick)], "side", fill="splash_line")
        quad(px, py, w, h, thick, "splash_card", "table")
        quad(px, py, w, row, thick, head, "table header")
        for k in range(1, rows + 1):
            ry = py + k * row
            quad(px + 7, ry + 6, 5, 5, thick, "splash_title" if k == 1 else "splash_line", "column key")
            quad(px + 19, ry + 6.5, (44, 56, 36, 50)[k % 4], 3.5, thick, "splash_to", "column")

    dbv_box(b, root, "Logo (assets/icon)", 57, 30, 46, 46)
    dbv_t(b, root, "RBeaver", 112, 53, size=20, color="splash_text", weight=W_BOLD)
    dbv_t(b, root, "0.1.0", 200, 58, size=11, color="splash_text")
    dbv_t(b, root, "RBEAVER", 56, 197, size=68, color="splash_title", weight=W_BOLD)
    dbv_t(b, root, "Universal Database Manager", 59, 247, size=16, color="splash_text")
    dbv_t(b, root, "Reading connections…", 60, 280, size=11, color="splash_text")
    b.rect(root, 600, 6, "splash_line", x=0, y=294, name="progress track")
    b.rect(root, 300, 6, "splash_title", x=0, y=294, name="progress")
    return root


def build(tokens) -> list[dict]:
    b = B()
    b.cmd("variable.createCollection", {"name": COLL, "modes": ALL_MODES})
    for key, vals in tokens.items():
        if key == "radius":
            b.cmd("variable.create", {"collection": COLL, "name": key, "type": "number",
                                      "values": {m: float(vals[m]) for m in ALL_MODES}})
        else:
            b.cmd("variable.create", {"collection": COLL, "name": key, "type": "color", "values": vals})

    def page(name, first=False):
        if first:
            b.cmd("page.rename", {"name": name})
        else:
            b.cmd("page.add", {"name": name})
            b.cmd("page.select", {"index": len(PAGES)})
        PAGES.append(name)
        b.cmd("page.setBackground", {"color": "#14181B"})

    GAP = 200
    STEP = 1920 + GAP
    page("Design system", first=True)
    design_system(b, tokens)
    icon_svg = OUT_DIR / "rbeaver-icon.png"
    if icon_svg.exists():
        b.cmd("file.import", {"path": str(icon_svg), "x": 1700, "y": 48}, "appicon")
        b.cmd("node.set", {"ids": [{"$ref": "appicon"}], "props": {"width": 320, "height": 320,
                                                                    "name": "App icon (assets/icon)"}})

    page("Workspace")
    for i, m in enumerate(ALL_MODES):
        dbv_workspace(b, m, i * STEP, 0)
        dbv_states(b, m, i * STEP, 1080 + GAP)
    page("Connection dialog")
    connection_picker(b, "Light", 0, 0)
    connection_settings(b, "Light", STEP, 0, "Main")
    connection_settings(b, "Light", 2 * STEP, 0, "SSH")
    connection_settings(b, "Dark", 0, 1080 + GAP, "Main")
    connection_settings(b, "Dark", STEP, 1080 + GAP, "SSL")
    connection_settings(b, "Light", 3 * STEP, 0, "Driver properties")
    host_key_dialog(b, "Light", 2 * STEP, 1080 + GAP)
    for i, kind in enumerate(("Basic", "TNS", "Custom")):
        oracle_settings(b, "Light", i * STEP, 2 * (1080 + GAP), kind)
    for i, m in enumerate(MODES):
        dangerous_query_dialog(b, m, i * STEP, 3 * (1080 + GAP))
        update_dialog(b, m, i * STEP, 4 * (1080 + GAP))
        ai_settings_dialog(b, m, i * STEP, 5 * (1080 + GAP))
        find_actions(b, m, i * STEP, 6 * (1080 + GAP))
        execution_plan(b, m, i * STEP, 7 * (1080 + GAP))
        mock_data_dialog(b, m, i * STEP, 8 * (1080 + GAP))
        compare_dialog(b, m, i * STEP, 9 * (1080 + GAP))
        compare_dialog(b, m, i * STEP, 10 * (1080 + GAP), data=True)
        git_dialog(b, m, i * STEP, 11 * (1080 + GAP))
        git_dialog(b, m, i * STEP, 12 * (1080 + GAP), history=True)
        ssh_question_dialog(b, m, i * STEP, 13 * (1080 + GAP))
        confirm_close_dialog(b, m, i * STEP, 14 * (1080 + GAP))
    page("Table editor")
    table_editor(b, "Light", 0, 0)
    table_editor(b, "Dark", STEP, 0)
    table_editor(b, "Light", 0, 1080 + GAP, "DDL")
    table_editor(b, "Dark", STEP, 1080 + GAP, "DDL")
    page("Data grid")
    grid_states(b, "Light", 0, 0)
    grid_states(b, "Dark", STEP, 0)
    page("ER diagram")
    er_diagram(b, "Light", 0, 0)
    er_diagram(b, "Dark", STEP, 0)
    for i, m in enumerate(MODES):
        er_diagram(b, m, i * STEP, 1080 + GAP, changes=3)
        for j, kind in enumerate(("Table", "Column", "Foreign Key")):
            er_form_dialog(b, m, i * STEP, (2 + j) * (1080 + GAP), kind)
        er_menus(b, m, i * STEP, 5 * (1080 + GAP))
    page("Preferences")
    for i, m in enumerate(MODES):
        for j, p in enumerate(PREFS):
            preferences(b, m, i * STEP, j * (1080 + GAP), p)
    for i, m in enumerate(ALL_MODES):
        theme_menu(b, m, i * 260, len(PREFS) * (1080 + GAP))
    page("Welcome")
    welcome(b, "Light", 0, 0)
    welcome(b, "Dark", STEP, 0)
    page("Splash")
    splash(b, tokens, 0, 0)
    return b.cmds


PAGES: list[str] = []


def main() -> int:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    src_icon = ROOT / "assets" / "icon" / "png" / "rbeaver-1024.png"
    if src_icon.exists():
        shutil.copy(src_icon, OUT_DIR / "rbeaver-icon.png")
    tokens = read_tokens()
    cmds = build(tokens)
    script = OUT_DIR / "rbeaver.script.json"
    script.write_text(json.dumps(cmds, ensure_ascii=False))
    print(f"{len(cmds)} commands → {script}")
    if "--no-run" in sys.argv:
        return 0
    out = OUT_DIR / "RBeaver.figcraft"
    r = subprocess.run(FLATPAK + ["run", str(script), "--out", str(out)], capture_output=True, text=True)
    if r.returncode != 0:
        lines = (r.stdout + r.stderr).strip().splitlines()
        print("\n".join(lines[-6:]))
        return r.returncode
    print(f"wrote {out}")
    renders = OUT_DIR / "renders"
    renders.mkdir(exist_ok=True)
    for i, name in enumerate(PAGES):
        png = renders / f"{i + 1:02d}-{name.lower().replace(' ', '-')}.png"
        rr = subprocess.run(FLATPAK + ["render", str(out), "--page", name, "-o", str(png), "--scale", "0.5"],
                            capture_output=True, text=True)
        print((rr.stdout + rr.stderr).strip())
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
