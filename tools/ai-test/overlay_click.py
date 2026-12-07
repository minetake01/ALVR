"""Click a named button or a (u, v) point on the overlay harness through MCP.

    python tools/ai-test/overlay_click.py <Surface|Panel> <label|icon|u,v> [--hand right] [--shot]

Examples:
    python tools/ai-test/overlay_click.py Toolbar Gear --shot
    python tools/ai-test/overlay_click.py Panel 0.25,0.3
"""
import json
import os
import sys
import time

sys.path.insert(0, os.path.dirname(__file__))
from mcp_call import Client, print_result  # noqa: E402


def text_json(result):
    for item in result.get("content", []):
        if item.get("type") == "text":
            return json.loads(item["text"])
    raise RuntimeError(result)


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    hand = "left" if "--left" in sys.argv else "right"
    shot = "--shot" in sys.argv
    if len(args) != 2:
        print(__doc__)
        sys.exit(2)
    surface, target = args
    c = Client()
    try:
        call = lambda name, a: c.request("tools/call", {"name": name, "arguments": a})
        if "," in target:
            u, v = (float(x) for x in target.split(","))
        else:
            buttons = text_json(call("xr_overlay_list_buttons", {"surface": surface}))["buttons"]
            match = [b for b in buttons
                     if target.lower() in (b["label"].lower(), (b["icon"] or "").lower())]
            if not match:
                names = [b["label"] or b["icon"] for b in buttons]
                raise SystemExit(f"no button '{target}' on {surface}; available: {names}")
            r = match[0]["rect_uv"]
            u, v = (r[0] + r[2]) / 2, (r[1] + r[3]) / 2
        aim = text_json(call("xr_overlay_aim_pose", {"surface": surface, "u": u, "v": v}))
        if "error" in aim:
            raise SystemExit(aim["error"])
        call("xr_openxr_set_controller_pose", {
            "hand": hand, "pose_type": "aim", "base_space": "stage",
            "position": aim["position"], "orientation": aim["orientation"]})
        time.sleep(0.3)
        call("xr_openxr_set_controller_input", {"hand": hand, "component": "Trigger", "value": 1})
        time.sleep(0.3)
        call("xr_openxr_set_controller_input", {"hand": hand, "component": "Trigger", "value": 0})
        time.sleep(0.5)
        print(f"clicked {surface} at ({u:.3f}, {v:.3f}) with {hand} hand")
        if shot:
            print_result("overlay_click", call("xr_openxr_capture_composited_image", {"eye": "left"}), 0)
    finally:
        c.close()


if __name__ == "__main__":
    main()
