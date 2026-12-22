#!/usr/bin/env python3
"""Generate the RBeaver design file for FigCraft.

Reads the theme tokens from docs/VISION.md (the same table the Rust theme is built from),
writes a FigCraft command script and runs it headless with `figcraft-cli`, producing
~/Documents/rbeaver-design/RBeaver.figcraft plus one PNG render per page.

Every colour in the file is a variable in the "RBeaver" collection with three modes
(Light / Dark — DBeaver's two themes). A frame's mode switches its whole subtree, so the same screen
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
MODES = ["Light", "Dark"]
FLATPAK = ["flatpak", "run", "--command=figcraft-cli", "ai.storyteller.figcraft"]

SANS = "Inter"
MONO = "JetBrains Mono"
W_REG, W_MED, W_SEMI, W_BOLD = "Regular", "Medium", "Semi Bold", "Bold"


# ----------------------------------------------------------------------------- tokens
def read_tokens() -> dict[str, dict[str, str]]:
    """Token table: | Token | Key | Light | Dark | Source |  (theme columns = between Key and Source)."""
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
    assert modes == MODES, f"token columns {modes} != MODES {MODES}"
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
    "dots": "M3.5 8 H3.6 M8 8 H8.1 M12.5 8 H12.6",
}

# engine badge: (abbr, token)
ENGINES = {"pg": ("Pg", "engine_pg"), "my": ("My", "engine_mysql"),
           "sl": ("Sl", "engine_sqlite"), "ch": ("Ch", "engine_ch")}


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
        b.text(btn, label, size=11, color="text_muted", mono=True)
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


def dialog_header(b: B, dlg, title, subtitle):
    hd = b.frame(dlg, "header", sh="fill", h=64, stroke="border", sides="b", layout="horizontal",
                 pad=[0, 20, 0, 20], gap=12, cross="center")
    col = b.frame(hd, "titles", sh="fill", sv="hug", layout="vertical", gap=3)
    b.text(col, title, size=16, weight=W_SEMI)
    b.text(col, subtitle, size=12, color="text_secondary")
    b.icon(hd, "close", color="text_muted")


def button(b: B, parent, label, primary=False, ghost=False, icon=None, w=None):
    f = b.frame(parent, f"button/{label}", h=28, w=w, sh=None if w else "hug",
                fill="accent" if primary else (None if ghost else "button_bg"),
                stroke=None if primary or ghost else "border", radius="r", layout="horizontal",
                pad=[0, 14, 0, 14], gap=6, cross="center", main="center")
    if icon:
        b.icon(f, icon, color="on_accent" if primary else "icon")
    b.text(f, label, size=12.5, weight=W_SEMI if primary else W_MED, color="on_accent" if primary else "text")
    return f


def dialog_footer(b: B, dlg, left=("Test Connection…",), right=(("< Back", False), ("Next >", False),
                                                                    ("Finish", True), ("Cancel", False))):
    ft = b.frame(dlg, "footer", sh="fill", h=56, stroke="border", sides="t", layout="horizontal",
                 pad=[0, 20, 0, 20], gap=8, cross="center")
    for l in left:
        button(b, ft, l, icon="link")
    b.frame(ft, "spacer", h=1, sh="fill")
    for l, p in right:
        button(b, ft, l, primary=p)


ENGINE_TILES = [("PostgreSQL", "pg", "SQL", True), ("MySQL", "my", "SQL", False), ("MariaDB", "my", "SQL", False),
                ("SQLite", "sl", "Embedded", False), ("ClickHouse", "ch", "Analytical", False),
                ("SQL Server", "pg", "SQL", False), ("DuckDB", "ch", "Embedded", False),
                ("Oracle", "my", "SQL", False)]


def connection_picker(b: B, mode, x, y):
    outer, dlg = scrim_dialog(b, mode, x, y, f"New connection 1 · engine — {mode}", 920, 640)
    dialog_header(b, dlg, "Connect to a database", "Select the database engine for the new connection")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="horizontal")
    cats = b.frame(body, "categories", w=180, sv="fill", fill="app_bg", stroke="border", sides="r",
                   layout="vertical", pad=[8, 6, 8, 6], gap=2)
    for c, on in [("All", True), ("Popular", False), ("SQL", False), ("Analytical", False), ("Embedded", False),
                  ("NoSQL", False)]:
        r = b.frame(cats, c, h=28, sh="fill", fill="selection" if on else None, radius="r",
                    layout="horizontal", pad=[0, 10, 0, 10], cross="center")
        b.text(r, c, size=12.5, weight=W_SEMI if on else W_REG, color="text" if on else "text_secondary")
    main = b.frame(body, "engines", sh="fill", sv="fill", layout="vertical", pad=16, gap=14)
    s = b.frame(main, "search", sh="fill", h=30, fill="input_bg", stroke="focus", radius="r",
                layout="horizontal", pad=[0, 10, 0, 10], gap=8, cross="center")
    b.icon(s, "search", color="text_muted")
    b.text(s, "Type to filter engines…", size=12.5, color="text_muted")
    grid = b.frame(main, "engine grid", sh="fill", sv="hug", layout="horizontal", gap=12, wrap=True)
    b.cmd("node.set", {"ids": [{"$ref": grid}], "props": {"crossGap": 12}})
    for name, kind, cat, sel in ENGINE_TILES:
        t = b.frame(grid, f"engine/{name}", w=164, h=112, fill="selection" if sel else "elevated",
                    stroke="focus" if sel else "border", radius=6, layout="vertical", pad=14, gap=8,
                    main="center", cross="center")
        engine_badge(b, t, kind, size=36)
        b.text(t, name, size=13, weight=W_SEMI)
        b.text(t, cat, size=11, color="text_muted")
    note = b.frame(main, "driver note", sh="fill", h=36, fill="app_bg", radius="r", layout="horizontal",
                   pad=[0, 12, 0, 12], gap=8, cross="center")
    b.icon(note, "check", color="success")
    b.text(note, "PostgreSQL driver (sqlx 0.8) is bundled — no download needed.", size=12, color="text_secondary")
    dialog_footer(b, dlg)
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
    box = b.frame(r, "box", w=14, h=14, fill="accent" if on else "input_bg", stroke=None if on else "border",
                  radius=3, layout="horizontal", main="center", cross="center")
    if on:
        b.icon(box, "check", color="on_accent", size=16)
    b.text(r, label, size=12.5)
    return r


def connection_settings(b: B, mode, x, y, tab="Main"):
    outer, dlg = scrim_dialog(b, mode, x, y, f"New connection 2 · {tab} — {mode}", 920, 640)
    dialog_header(b, dlg, "Connection settings — PostgreSQL", "prod-postgres · 10.0.4.12")
    tabs_strip(b, dlg, [(t, t == tab) for t in ("Main", "SSH", "SSL", "Driver properties", "Initialization")],
               h=34, name="settings tabs", fill="panel")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="vertical", pad=20, gap=16)
    if tab == "Main":
        b.text(body, "Server", size=12, weight=W_SEMI, color="accent", upper=True, spacing=0.6)
        r = b.frame(body, "r1", sh="fill", sv="hug", layout="horizontal", gap=12)
        field(b, r, "Host", "10.0.4.12", mono=True)
        field(b, r, "Port", "5432", w=110, mono=True)
        r = b.frame(body, "r2", sh="fill", sv="hug", layout="horizontal", gap=12)
        field(b, r, "Database", "shop", mono=True)
        field(b, r, "Connection name", "prod-postgres")
        b.text(body, "Authentication", size=12, weight=W_SEMI, color="accent", upper=True, spacing=0.6)
        r = b.frame(body, "r3", sh="fill", sv="hug", layout="horizontal", gap=12)
        field(b, r, "Username", "app_readonly", mono=True)
        field(b, r, "Password", "••••••••••••", focus=True)
        r = b.frame(body, "r4", sh="fill", sv="hug", layout="horizontal", gap=24)
        checkbox(b, r, "Save password in OS keychain", True)
        checkbox(b, r, "Show all databases", False)
        checkbox(b, r, "Read-only connection", True)
        url = b.frame(body, "url", sh="fill", h=30, fill="app_bg", radius="r", layout="horizontal",
                      pad=[0, 10, 0, 10], gap=8, cross="center")
        b.text(url, "URL", size=11, weight=W_BOLD, color="text_muted")
        b.text(url, "postgres://app_readonly@10.0.4.12:5432/shop?sslmode=verify-full", size=12, mono=True,
               color="text_secondary")
    elif tab == "SSH":
        checkbox(b, body, "Use SSH tunnel", True)
        r = b.frame(body, "r1", sh="fill", sv="hug", layout="horizontal", gap=12)
        field(b, r, "Jump host", "bastion.internal", mono=True)
        field(b, r, "Port", "22", w=110, mono=True)
        r = b.frame(body, "r2", sh="fill", sv="hug", layout="horizontal", gap=12)
        field(b, r, "User", "deploy", mono=True)
        field(b, r, "Auth method", "Public key  ▾")
        field(b, body, "Private key", "~/.ssh/id_ed25519", mono=True)
        field(b, body, "Passphrase", "Stored in OS keychain", placeholder=True)
        checkbox(b, body, "Keep-alive every 30 s", True)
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


def table_editor(b: B, mode, x, y):
    root, body = shell(b, None, f"Table editor — orders — {mode}", mode, x, y, pending=0, manual=False)
    navigator(b, body)
    center = b.frame(body, "Editor area", sh="fill", sv="fill", layout="vertical", fill="editor_bg")
    tabs_strip(b, center, [("Script-1.sql", False, "file", "prod-postgres"),
                           ("orders", True, "table", "shop.public", True)], name="Editor tabs")
    head = b.frame(center, "object header", sh="fill", h=48, fill="panel", stroke="border", sides="b",
                   layout="horizontal", pad=[0, 16, 0, 16], gap=10, cross="center")
    b.icon(head, "table", color="icon_table")
    b.text(head, "public.orders", size=15, weight=W_SEMI)
    b.text(head, "612,048 rows · 148 MB · owner app", size=12, color="text_secondary", sh="fill")
    button(b, head, "Save", primary=True, icon="save")
    button(b, head, "Revert")
    tabs_strip(b, center, [(t, t == "Columns") for t in ("Properties", "Data", "Columns", "Keys", "Indexes",
                                                          "Foreign keys", "DDL", "ER Diagram")],
               h=32, name="object tabs")
    cols = [("#", "", 44, "right"), ("Column", "", 200, "left"), ("Data type", "", 180, "left"),
            ("Not null", "", 90, "left"), ("Default", "", 260, "left"), ("Key", "", 200, "left")]
    g = b.frame(center, "Columns", sh="fill", sv="fill", layout="vertical")
    hd = b.frame(g, "header", h=30, sh="fill", fill="grid_header", stroke="border", sides="b",
                 layout="horizontal", cross="center")
    for n, _, w, _a in cols:
        c = b.frame(hd, n, w=w, h=30, stroke="grid_line", sides="r", layout="horizontal", pad=[0, 8, 0, 8],
                    cross="center")
        b.text(c, n, size=12, weight=W_SEMI)
    for i, (n, typ, nn, dflt, key, new) in enumerate(COLUMNS):
        r = b.frame(g, n, h=26, sh="fill", fill="pending" if new else ("grid_alt" if i % 2 else None),
                    stroke="grid_line", sides="b", layout="horizontal", cross="center")
        vals = [str(i + 1), n, typ, "", dflt, key]
        for j, ((cn, _, w, _a), v) in enumerate(zip(cols, vals)):
            c = b.frame(r, cn, w=w, h=26, stroke="grid_line", sides="r", layout="horizontal", pad=[0, 8, 0, 8],
                        gap=6, cross="center", main="max" if j == 0 else None)
            if j == 3:
                box = b.frame(c, "box", w=14, h=14, fill="accent" if nn else "input_bg",
                              stroke=None if nn else "border", radius=3, layout="horizontal", main="center",
                              cross="center")
                if nn:
                    b.icon(box, "check", color="on_accent")
                continue
            if j == 1 and key == "PK":
                b.icon(c, "key", color="accent")
            if j == 5 and key.startswith("FK"):
                b.icon(c, "link", color="icon_index")
            b.text(c, v, size=12.5, mono=j in (1, 2, 4), color="text_muted" if j == 0 else
                   ("syn_keyword" if j == 2 else "text"), weight=W_SEMI if j == 1 and new else W_REG)
    b.frame(g, "fill", sh="fill", sv="fill")
    ddl = b.frame(center, "Pending DDL", sh="fill", h=150, fill="panel", stroke="border", sides="t", layout="vertical")
    hd = b.frame(ddl, "hd", sh="fill", h=30, layout="horizontal", pad=[0, 12, 0, 12], gap=8, cross="center")
    b.icon(hd, "history", color="warning")
    b.text(hd, "Pending DDL · 2 statements", size=12, weight=W_SEMI)
    code_block(b, ddl, ["ALTER TABLE public.orders ADD COLUMN coupon_id int8;",
                        "ALTER TABLE public.orders ADD CONSTRAINT orders_coupon_fk",
                        "    FOREIGN KEY (coupon_id) REFERENCES public.coupons (id);"], name="ddl", sv="fill")
    status_bar(b, root, left=("prod-postgres", "shop.public.orders", "Auto-commit"),
               items_right=("9 columns · 1 new", "RBeaver 0.1.0"))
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


def er_diagram(b: B, mode, x, y):
    root, body = shell(b, None, f"ER diagram — shop.public — {mode}", mode, x, y, pending=0, manual=False)
    navigator(b, body)
    center = b.frame(body, "Editor area", sh="fill", sv="fill", layout="vertical", fill="editor_bg")
    tabs_strip(b, center, [("Script-1.sql", False, "file"), ("shop.public", True, "schema", "ER diagram")],
               name="Editor tabs")
    tb = b.frame(center, "diagram toolbar", sh="fill", h=36, fill="panel", stroke="border", sides="b",
                 layout="horizontal", pad=[0, 10, 0, 10], gap=6, cross="center")
    for ic in ("search", "plus", "collapse", "refresh"):
        bt = b.frame(tb, ic, w=26, h=26, layout="horizontal", main="center", cross="center", radius="r")
        b.icon(bt, ic)
    b.text(tb, "100%", size=12, color="text_secondary")
    b.frame(tb, "spacer", h=1, sh="fill")
    b.text(tb, "12 tables · 11 relations · auto layout", size=12, color="text_muted")
    canvas = b.frame(center, "canvas", sh="fill", sv="fill", fill="app_bg")
    TW = 240
    pos = {}
    for name, (tx, ty, cols) in ER_TABLES.items():
        pos[name] = (tx, ty, 34 + 24 * len(cols))
    for a, c in ER_LINKS:
        ax, ay, ah = pos[a]
        cx, cy, ch = pos[c]
        x1, y1 = (ax, ay + 50) if ax > cx else (ax + TW, ay + 50)
        x2, y2 = (cx + TW, cy + 17) if ax > cx else (cx, cy + 17)
        if ax == cx:
            x1, y1, x2, y2 = ax + 40, ay, cx + 40, cy + ch
        mx = (x1 + x2) / 2
        path = f"M{x1} {y1} C{mx} {y1} {mx} {y2} {x2} {y2}"
        b.cmd("node.create", {"type": "vector", "name": f"{a}→{c}", "path": path, "x": 0,
                              "y": 0, "parent": {"$ref": canvas}, "select": False,
                              "props": {"fill": "none", "stroke": {"$var": "focus" if "orders" in (a, c) else "border"},
                                        "strokeWeight": 1.5}})
    for name, (tx, ty, cols) in ER_TABLES.items():
        sel = name == "orders"
        t = b.frame(canvas, f"table/{name}", w=TW, x=tx, y=ty, fill="panel", stroke="focus" if sel else "border",
                    radius="r", layout="vertical", sv="hug")
        if sel:
            b.cmd("node.set", {"ids": [{"$ref": t}], "props": {"strokeWeight": 2}})
        hd = b.frame(t, "hd", sh="fill", h=34, fill="selection" if sel else "grid_header", stroke="border",
                     sides="b", layout="horizontal", pad=[0, 10, 0, 10], gap=8, cross="center")
        b.icon(hd, "table", color="icon_table")
        b.text(hd, name, size=12.5, weight=W_SEMI)
        for c in cols:
            parts = c.split()
            r = b.frame(t, parts[0], sh="fill", h=24, layout="horizontal", pad=[0, 10, 0, 10], gap=6,
                        cross="center")
            if "PK" in parts:
                b.icon(r, "key", color="accent")
            elif "FK" in parts:
                b.icon(r, "link", color="icon_index")
            else:
                b.frame(r, "i", w=16, h=16)
            b.text(r, parts[0], size=12, mono=True, sh="fill")
            b.text(r, parts[1], size=11, mono=True, color="text_muted")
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


def preferences(b: B, mode, x, y, page="Appearance"):
    outer, dlg = scrim_dialog(b, mode, x, y, f"Preferences — {page} — {mode}", 1040, 720)
    dialog_header(b, dlg, "Preferences", f"User settings › {page}")
    body = b.frame(dlg, "body", sh="fill", sv="fill", layout="horizontal")
    nav = b.frame(body, "pages", w=220, sv="fill", fill="app_bg", stroke="border", sides="r", layout="vertical",
                  pad=[8, 6, 8, 6], gap=2)
    for p, depth in [("Appearance", 0), ("Editors", 0), ("SQL Editor", 1), ("Data Grid", 1), ("Connections", 0),
                     ("Drivers", 0), ("Keys", 0), ("Network / Proxy", 0), ("Updates", 0)]:
        on = p == page
        r = b.frame(nav, p, h=28, sh="fill", fill="selection" if on else None, radius="r", layout="horizontal",
                    pad=[0, 10, 0, 10 + 14 * depth], cross="center")
        b.text(r, p, size=12.5, weight=W_SEMI if on else W_REG, color="text" if on else "text_secondary")
    main = b.frame(body, "content", sh="fill", sv="fill", layout="vertical", pad=20, gap=16)
    if page == "Appearance":
        b.text(main, "Theme", size=12, weight=W_SEMI, color="accent", upper=True, spacing=0.6)
        row = b.frame(main, "themes", sh="fill", sv="hug", layout="horizontal", gap=14)
        for m, desc in (("Light", "DBeaver Light · default"), ("Dark", "DBeaver Dark")):
            on = m == mode
            card = b.frame(row, f"theme/{m}", w=236, sv="hug", fill="elevated", stroke="focus" if on else "border",
                           radius=6, layout="vertical", pad=10, gap=8)
            if on:
                b.cmd("node.set", {"ids": [{"$ref": card}], "props": {"strokeWeight": 2}})
            prev = b.frame(card, "preview", sh="fill", h=120, fill="app_bg", stroke="border", radius="r",
                           layout="vertical")
            b.set_mode(prev, m)
            b.frame(prev, "menu", sh="fill", h=12, fill="menu_bg", stroke="border", sides="b")
            pb = b.frame(prev, "body", sh="fill", sv="fill", layout="horizontal")
            pn = b.frame(pb, "nav", w=56, sv="fill", fill="panel", stroke="border", sides="r", layout="vertical",
                         pad=6, gap=5)
            for _ in range(5):
                b.rect(pn, 40, 4, "text_muted", radius=2)
            pe = b.frame(pb, "editor", sh="fill", sv="fill", fill="editor_bg", layout="vertical", pad=8, gap=6)
            for col, wd in (("syn_keyword", 50), ("syn_ident", 90), ("syn_string", 70), ("syn_function", 60)):
                b.rect(pe, wd, 5, col, radius=2)
            b.rect(pe, 120, 14, "selection", radius=2)
            lr = b.frame(card, "label", sh="fill", h=20, layout="horizontal", gap=8, cross="center")
            b.text(lr, m, size=13, weight=W_SEMI, sh="fill")
            b.text(lr, desc, size=11.5, color="text_muted")
        b.text(main, "Fonts & density", size=12, weight=W_SEMI, color="accent", upper=True, spacing=0.6)
        r = b.frame(main, "fonts", sh="fill", sv="hug", layout="horizontal", gap=12)
        field(b, r, "UI font", "Inter · 13 px")
        field(b, r, "Editor & grid font", "JetBrains Mono · 13 px", mono=True)
        field(b, r, "Row height", "Compact · 24 px", w=200)
        checkbox(b, main, "Follow system light / dark", False)
        checkbox(b, main, "Show NULL as [NULL]", True)
        checkbox(b, main, "Zebra-stripe result rows", True)
    else:
        top = b.frame(main, "keymap", sh="fill", sv="hug", layout="horizontal", gap=12, cross="max")
        field(b, top, "Keymap", "DBeaver (default)  ▾", w=260)
        field(b, top, "Filter commands", "Type a command or shortcut…", placeholder=True)
        warn = b.frame(main, "conflict", sh="fill", h=34, fill="pending", radius="r", layout="horizontal",
                       pad=[0, 12, 0, 12], gap=8, cross="center")
        b.icon(warn, "key", color="warning")
        b.text(warn, "Ctrl+Shift+F is bound twice (Format SQL, Search objects). DBeaver resolves it by focus: "
                     "editor → Format, navigator → Search.", size=12, color="text")
        tbl = b.frame(main, "shortcuts", sh="fill", sv="fill", stroke="border", radius="r", layout="vertical")
        hd = b.frame(tbl, "hd", sh="fill", h=28, fill="grid_header", stroke="border", sides="b", layout="horizontal",
                     cross="center")
        for n, w in (("Category", 150), ("Command", 330), ("Shortcut", 220)):
            c = b.frame(hd, n, w=w, h=28, layout="horizontal", pad=[0, 10, 0, 10], cross="center")
            b.text(c, n, size=12, weight=W_SEMI)
        for i, (cat, cmd, keys, conflict) in enumerate(SHORTCUTS[:15]):
            r = b.frame(tbl, cmd, sh="fill", h=26, fill="grid_alt" if i % 2 else None, stroke="grid_line",
                        sides="b", layout="horizontal", cross="center")
            c = b.frame(r, "cat", w=150, h=26, layout="horizontal", pad=[0, 10, 0, 10], cross="center")
            b.text(c, cat, size=12, color="text_secondary")
            c = b.frame(r, "cmd", w=330, h=26, layout="horizontal", pad=[0, 10, 0, 10], cross="center")
            b.text(c, cmd, size=12.5)
            c = b.frame(r, "keys", w=220, h=26, layout="horizontal", pad=[0, 10, 0, 10], gap=4, cross="center")
            for k in keys.split("+"):
                kc = b.frame(c, k, h=18, fill="elevated", stroke="warning" if conflict else "border", radius=3,
                             layout="horizontal", pad=[0, 5, 0, 5], cross="center", sh="hug")
                b.text(kc, k, size=11, mono=True, weight=W_MED)
    dialog_footer(b, dlg, left=("Restore defaults",), right=(("Apply", False), ("Apply and Close", True),
                                                             ("Cancel", False)))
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
    b.text(root, "Variables collection “RBeaver” · modes Light / Dark · generated from docs/VISION.md",
           size=15, color="#5E6772")
    cols = b.frame(root, "modes", sh="fill", sv="hug", layout="horizontal", gap=24)
    for m in MODES:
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
def build(tokens) -> list[dict]:
    b = B()
    b.cmd("variable.createCollection", {"name": COLL, "modes": MODES})
    for key, vals in tokens.items():
        if key == "radius":
            b.cmd("variable.create", {"collection": COLL, "name": key, "type": "number",
                                      "values": {m: float(vals[m]) for m in MODES}})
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
    for i, m in enumerate(MODES):
        workspace(b, m, i * STEP, 0)
    page("Connection dialog")
    connection_picker(b, "Light", 0, 0)
    connection_settings(b, "Light", STEP, 0, "Main")
    connection_settings(b, "Light", 2 * STEP, 0, "SSH")
    connection_settings(b, "Dark", 0, 1080 + GAP, "Main")
    connection_settings(b, "Dark", STEP, 1080 + GAP, "SSL")
    page("Table editor")
    table_editor(b, "Light", 0, 0)
    table_editor(b, "Dark", STEP, 0)
    page("Data grid")
    grid_states(b, "Light", 0, 0)
    grid_states(b, "Dark", STEP, 0)
    page("ER diagram")
    er_diagram(b, "Light", 0, 0)
    er_diagram(b, "Dark", STEP, 0)
    page("Preferences")
    preferences(b, "Light", 0, 0, "Appearance")
    preferences(b, "Light", STEP, 0, "Keys")
    preferences(b, "Dark", 2 * STEP, 0, "Keys")
    page("Welcome")
    welcome(b, "Light", 0, 0)
    welcome(b, "Dark", STEP, 0)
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
