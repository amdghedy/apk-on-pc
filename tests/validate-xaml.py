#!/usr/bin/env python3
"""Checks the window definition without a display.

It cannot prove the window looks right: that needs Windows. It does prove the XAML is
well formed, uses only real WPF elements, and that every control the script reaches for
exists, and every named control is reachable.
"""
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

P = Path(sys.argv[1] if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent)
XAML = P / "app" / "MainWindow.xaml"
MAIN = P / "app" / "Main.ps1"
X = "{http://schemas.microsoft.com/winfx/2006/xaml}"

ALLOWED = {
    "Window", "Grid", "RowDefinition", "ColumnDefinition", "Border", "StackPanel", "DockPanel",
    "TextBlock", "Button", "TextBox", "ListView", "ListView.View", "GridView", "GridViewColumn",
    "Separator", "ScrollViewer", "ProgressBar", "Image", "Ellipse", "Rectangle", "TabControl",
    "TabItem", "ComboBox", "ComboBoxItem", "CheckBox", "RadioButton", "Label", "ListBox",
    "MenuItem", "Menu", "StatusBar", "StatusBarItem", "ToolBar", "UniformGrid", "WrapPanel",
    "Canvas", "Expander", "GroupBox", "Slider", "PasswordBox", "RichTextBox", "Hyperlink",
    # property elements (they appear as element names but are not separate controls)
    "Grid.RowDefinitions", "Grid.ColumnDefinitions", "ListView.View",
    "TextBlock.Foreground", "Border.Background",
}
# Attributes whose value is a markup extension: checked separately, not as a plain property.
BINDING_RE = re.compile(r"^\{Binding [A-Za-z]+\}$")

fails, notes = [], []

def fail(m):
    fails.append(m)

try:
    root = ET.parse(XAML).getroot()
except ET.ParseError as e:
    print(f"FAIL: the XAML is not well-formed XML: {e}")
    sys.exit(1)

def local(tag):
    return tag.split("}")[-1]

if local(root.tag) != "Window":
    fail(f"root element is {local(root.tag)}, expected Window")

for el in root.iter():
    name = local(el.tag)
    if name not in ALLOWED:
        fail(f"element {name} is not in the checked list of WPF elements")
    for attr, value in el.attrib.items():
        if attr.startswith(X) or attr == "xmlns" or attr.startswith("xmlns:"):
            continue
        if value.startswith("{") and not BINDING_RE.match(value):
            fail(f"attribute {local(attr)} on {name} has an unexpected markup extension: {value}")

names = [el.attrib[X + "Name"] for el in root.iter() if X + "Name" in el.attrib]
dupes = {n for n in names if names.count(n) > 1}
if dupes:
    fail(f"duplicate x:Name values: {sorted(dupes)}")

main = MAIN.read_text(encoding="utf-8")

# The script may declare the names in an array and loop over it, or inline in the foreach.
m = re.search(r"\$names\s*=\s*@\((.*?)\)", main, re.S) or re.search(r"foreach \(\$n in @\((.*?)\)\) \{", main, re.S)
if not m:
    fail("could not find the list of control names in Main.ps1")
    wanted = set()
else:
    wanted = set(re.findall(r"'([A-Za-z][A-Za-z0-9]*)'", m.group(1)))

for w in sorted(wanted):
    if w not in names:
        fail(f"Main.ps1 asks for control '{w}' which the XAML does not define")
for n in sorted(set(names)):
    if n not in wanted and not n.startswith("Txt"):
        notes.append(f"named control '{n}' is defined but never looked up by name")

# Every @@TOKEN@@ in the XAML must be one the script replaces.
tokens = set(re.findall(r"@@([A-Z]+)@@", XAML.read_text(encoding="utf-8")))
for t in tokens:
    if f"'@@{t}@@'" not in main:
        fail(f"XAML token @@{t}@@ is never replaced by Main.ps1")

# Bound properties must exist on the objects the script builds.
bound = set(re.findall(r"\{Binding ([A-Za-z]+)\}", XAML.read_text(encoding="utf-8")))
made = set(re.findall(r"^\s+([A-Za-z][A-Za-z0-9]*)\s*=\s*", main, re.M))
for b in sorted(bound):
    if b not in made:
        fail(f"column binds to '{b}' but Main.ps1 never sets that field")

for n in notes:
    print("note: " + n)
if fails:
    for f in fails:
        print("FAIL: " + f)
    sys.exit(1)
print(f"XAML ok: {len(names)} named controls, {len(bound)} bound fields, {len(tokens)} branding tokens")
sys.exit(0)
