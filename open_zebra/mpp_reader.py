"""Zero-dependency native Microsoft Project binary (.mpp) reader.

Parses OLE2 Compound File Binary Format (MS-CFB) containers directly using only
Python 3's standard library (`struct`, `datetime`, `re`), extracting:
  - Full WBS Outline Hierarchy (`OutlineLevel` & sequential `ID` row ordering)
  - Task Names, Durations, Milestones, Start/Finish Dates, and Custom Text1/2/3 Quantity & Unit fields
  - All Active Predecessor Constraint Links (`FS`, `SS`, `FF`, `SF` + positive/negative `Lag` days)
  - Deleted-slot filtering (`FixedMeta` active flags) so edited/copied `.mpp` templates import cleanly.
"""

from __future__ import annotations

import datetime
import pathlib
import re
import struct
from typing import Any

from .models import ProjectMeta, ScheduleProject, ScheduleTask

_CFB_MAGIC = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"
_MPP_EPOCH = datetime.date(1983, 12, 31)
_UNIT_WORDS = {
    "m", "m2", "m3", "m²", "m³", "㎡", "km", "cm", "mm",
    "项", "座", "根", "束", "榀", "台", "套", "处", "个", "孔", "延米", "t", "kg",
}


class _CfbContainer:
    """Minimal pure-stdlib OLE2 Compound File Binary Format (MS-CFB) stream reader."""

    def __init__(self, data: bytes) -> None:
        if len(data) < 512 or data[:8] != _CFB_MAGIC:
            raise ValueError("该文件不是有效的 OLE2 复合文档 (.mpp)")
        self.data = data
        _, _, _, sec_shift, mini_shift = struct.unpack_from("<HHHHH", data, 0x18)
        self.sec_size = 1 << sec_shift
        self.mini_size = 1 << mini_shift
        (
            _,
            _,
            first_dir_sec,
            _,
            self.mini_cutoff,
            first_minifat_sec,
            num_minifat_secs,
            first_difat_sec,
            num_difat_secs,
        ) = struct.unpack_from("<IIIIIIIII", data, 0x28)

        difat = list(struct.unpack_from("<109I", data, 0x4C))
        cur_dif = first_difat_sec
        ints_per_sec = self.sec_size // 4
        for _ in range(num_difat_secs):
            if cur_dif >= 0xFFFFFFFE:
                break
            off = (cur_dif + 1) * self.sec_size
            if off + self.sec_size > len(data):
                break
            ents = struct.unpack_from(f"<{ints_per_sec}I", data, off)
            difat.extend(ents[:-1])
            cur_dif = ents[-1]

        self.fat: list[int] = []
        for s in difat:
            if s < 0xFFFFFFFE:
                off = (s + 1) * self.sec_size
                if off + self.sec_size <= len(data):
                    self.fat.extend(struct.unpack_from(f"<{ints_per_sec}I", data, off))

        self.minifat: list[int] = []
        if first_minifat_sec < 0xFFFFFFFE and num_minifat_secs > 0:
            mf_bytes = self._read_fat_chain(first_minifat_sec)
            if len(mf_bytes) >= 4:
                self.minifat = list(struct.unpack_from(f"<{len(mf_bytes) // 4}I", mf_bytes, 0))

        dir_bytes = self._read_fat_chain(first_dir_sec)
        self.nodes: list[dict[str, Any]] = []
        for i in range(0, len(dir_bytes), 128):
            ch = dir_bytes[i : i + 128]
            if len(ch) < 128:
                break
            nlen, otype, _, left, right, child = struct.unpack_from("<HBBIII", ch, 64)
            name = (
                ch[: max(0, nlen - 2)].decode("utf-16le", errors="replace")
                if (otype != 0 and nlen >= 2)
                else ""
            )
            st, sz = struct.unpack_from("<II", ch, 116)
            self.nodes.append(
                {
                    "name": name,
                    "type": otype,
                    "left": left,
                    "right": right,
                    "child": child,
                    "start": st,
                    "size": sz,
                }
            )

        if not self.nodes:
            raise ValueError("OLE2 目录树为空，无法解析 .mpp")
        root = self.nodes[0]
        self.mini_stream = (
            self._read_fat_chain(root["start"])[: root["size"]]
            if (root["start"] < 0xFFFFFFFE and root["size"] > 0)
            else b""
        )
        self.paths: dict[str, dict[str, Any]] = {}
        self._walk_storage(0, "")

    def _read_fat_chain(self, start_sec: int) -> bytes:
        out = bytearray()
        cur = start_sec
        seen: set[int] = set()
        while cur < 0xFFFFFFFE and cur not in seen and cur < len(self.fat):
            seen.add(cur)
            off = (cur + 1) * self.sec_size
            out.extend(self.data[off : off + self.sec_size])
            cur = self.fat[cur]
        return bytes(out)

    def _walk_rb(self, idx: int, acc: set[int]) -> None:
        if idx == 0xFFFFFFFF or idx >= len(self.nodes) or idx in acc:
            return
        nd = self.nodes[idx]
        if nd["type"] == 0:
            return
        acc.add(idx)
        self._walk_rb(nd["left"], acc)
        self._walk_rb(nd["right"], acc)

    def _walk_storage(self, idx: int, prefix: str) -> None:
        kids: set[int] = set()
        self._walk_rb(self.nodes[idx]["child"], kids)
        for k in sorted(kids):
            nd = self.nodes[k]
            nm = nd["name"].strip()
            p = f"{prefix}/{nm}" if prefix else nm
            self.paths[p] = nd
            if nd["type"] == 1:
                self._walk_storage(k, p)

    def read_stream(self, path: str) -> bytes:
        nd = self.paths.get(path)
        if not nd or nd["size"] == 0 or nd["start"] >= 0xFFFFFFFE:
            return b""
        sz = nd["size"]
        if sz < self.mini_cutoff:
            out = bytearray()
            cur = nd["start"]
            seen: set[int] = set()
            while cur < 0xFFFFFFFE and cur not in seen and cur < len(self.minifat) and len(out) < sz:
                seen.add(cur)
                off = cur * self.mini_size
                out.extend(self.mini_stream[off : off + self.mini_size])
                cur = self.minifat[cur]
            return bytes(out[:sz])
        return self._read_fat_chain(nd["start"])[:sz]


def _decode_utf16z(raw: bytes) -> str:
    if not raw:
        return ""
    return raw.decode("utf-16le", errors="ignore").split("\x00", 1)[0].strip()


def _parse_custom_qty_unit_note(fields: dict[int, bytes]) -> tuple[str, float, str, str]:
    """Extract engineering quantity, numeric_qty, unit, and optional note from MS Project Text1..Text5."""
    texts: list[str] = []
    for fid in (51, 54, 57, 60, 63):  # Text1 .. Text5
        s = _decode_utf16z(fields.get(fid, b""))
        if s and s not in ("无", "-", "/"):
            texts.append(s)

    qty_num_s = ""
    numeric_qty = 0.0
    unit_s = ""
    notes: list[str] = []

    for s in texts:
        if not unit_s and (s.lower() in _UNIT_WORDS or s in _UNIT_WORDS):
            unit_s = s
        elif not qty_num_s and re.match(r"^[+-]?\d+(?:\.\d+)?$", s):
            numeric_qty = float(s)
            qty_num_s = f"{numeric_qty:g}"
        elif not qty_num_s and re.match(r"^([+-]?\d+(?:\.\d+)?)\s*([A-Za-z㎡³²项座根束榀台套t]+)$", s):
            m = re.match(r"^([+-]?\d+(?:\.\d+)?)\s*([A-Za-z㎡³²项座根束榀台套t]+)$", s)
            if m:
                numeric_qty = float(m.group(1))
                qty_num_s = f"{numeric_qty:g}"
                unit_s = unit_s or m.group(2)
        else:
            notes.append(s)

    qty_disp = f"{qty_num_s}{unit_s}" if qty_num_s else unit_s
    return qty_disp, numeric_qty, unit_s, " ".join(notes)


def import_msproject_mpp(path: pathlib.Path | str) -> tuple[ScheduleProject, dict[str, Any]]:
    """Directly parse a binary Microsoft Project `.mpp` file into an OpenZebra `ScheduleProject`."""
    p = pathlib.Path(path)
    return import_msproject_mpp_bytes(p.read_bytes(), title_fallback=p.stem)


def import_msproject_mpp_bytes(
    raw_bytes: bytes,
    title_fallback: str = "MSProject导入进度计划",
) -> tuple[ScheduleProject, dict[str, Any]]:
    cfb = _CfbContainer(raw_bytes)
    ver_root = next(
        (v for v in ("114", "112", "19", "18") if f"{v}/TBkndTask/FixedMeta" in cfb.paths),
        "",
    )
    if not ver_root:
        raise ValueError("未在 .mpp 文件中识别出支持的任务表结构（支持 Project 2003~2024 .mpp）")

    fm = cfb.read_stream(f"{ver_root}/TBkndTask/FixedMeta")
    fd = cfb.read_stream(f"{ver_root}/TBkndTask/FixedData")
    vm = cfb.read_stream(f"{ver_root}/TBkndTask/VarMeta")
    vd = cfb.read_stream(f"{ver_root}/TBkndTask/Var2Data")
    cfm = cfb.read_stream(f"{ver_root}/TBkndCons/FixedMeta")
    cfd = cfb.read_stream(f"{ver_root}/TBkndCons/FixedData")

    if len(fm) < 16 or len(vm) < 24:
        raise ValueError(".mpp 任务元数据流不完整")

    # 1. Parse Variable-length task properties (VarMeta + Var2Data)
    _, _, v_cnt, _, _, _ = struct.unpack_from("<IIIIII", vm, 0)
    vmap: dict[int, dict[int, bytes]] = {}
    for i in range(v_cnt):
        pos = 24 + i * 12
        if pos + 12 > len(vm):
            break
        uid, v_off, tag = struct.unpack_from("<III", vm, pos)
        if v_off + 4 <= len(vd):
            slen = struct.unpack_from("<I", vd, v_off)[0]
            if 0 <= slen <= len(vd) - v_off - 4:
                vmap.setdefault(uid, {})[tag & 0xFFFF] = vd[v_off + 4 : v_off + 4 + slen]

    # Check root task UID=0 title if meaningful
    root_title = _decode_utf16z(vmap.get(0, {}).get(14, b""))
    if not root_title or re.match(r"^(msproj\d*|project\d*|项目\d*)$", root_title, re.I):
        proj_title = title_fallback
    else:
        # Prefer filename stem when root_title was left over from an older copied .mpp template
        proj_title = title_fallback if (title_fallback and title_fallback != "MSProject导入进度计划") else root_title

    # 2. Parse Fixed-length task records (FixedMeta + FixedData)
    _, _, active_slot_limit, _ = struct.unpack_from("<IIII", fm, 0)
    body_len = len(fm) - 16
    meta_step = 47 if (body_len % 47 == 0) else next((s for s in (48, 42, 40, 36, 16, 12) if body_len % s == 0), 47)
    max_slots = min(active_slot_limit, body_len // meta_step)

    extracted: list[dict[str, Any]] = []
    for i in range(max_slots):
        em = fm[16 + i * meta_step : 16 + (i + 1) * meta_step]
        fl, off = struct.unpack_from("<II", em, 0)
        # Skip deleted (0x02) and negative sentinel (0x04) slots
        if (fl & 0x06) != 0 or off + 176 > len(fd):
            continue
        rec = fd[off : min(len(fd), off + 202)]
        row_id, uid = struct.unpack_from("<ii", rec, 0)
        if row_id <= 0 or uid <= 0:
            continue

        props = vmap.get(uid, {})
        name = _decode_utf16z(props.get(14, b""))
        if not name:
            continue

        outline_lvl = max(1, min(6, struct.unpack_from("<H", rec, 172)[0] or 1))
        dur_raw = struct.unpack_from("<i", rec, 84)[0]
        dur_unit_bytes = props.get(179, b"")
        dur_unit = struct.unpack_from("<H", dur_unit_bytes, 0)[0] if len(dur_unit_bytes) >= 2 else 7
        dur_div = 14400.0 if (dur_unit & 0xFF) in (39, 40, 55) else 4800.0
        dur_days = max(0, int(round(dur_raw / dur_div)))

        _, s_days = struct.unpack_from("<HH", rec, 96)
        _, e_days = struct.unpack_from("<HH", rec, 100)
        if not (10000 <= s_days <= 35000):
            _, s_days = struct.unpack_from("<HH", rec, 104)
        if not (10000 <= e_days <= 35000):
            _, e_days = struct.unpack_from("<HH", rec, 108)

        s_iso = (_MPP_EPOCH + datetime.timedelta(days=s_days)).isoformat() if 10000 <= s_days <= 35000 else ""
        e_iso = (_MPP_EPOCH + datetime.timedelta(days=e_days)).isoformat() if 10000 <= e_days <= 35000 else ""

        qty_disp, numeric_qty, unit_s, note_s = _parse_custom_qty_unit_note(props)
        is_ms = dur_days == 0

        extracted.append(
            {
                "row_id": row_id,
                "uid": uid,
                "name": name,
                "level": outline_lvl,
                "duration": 0 if is_ms else max(1, dur_days),
                "milestone": is_ms,
                "start_date": s_iso,
                "end_date": e_iso,
                "quantity": qty_disp,
                "numeric_qty": numeric_qty,
                "unit": unit_s,
                "note": note_s,
            }
        )

    if not extracted:
        raise ValueError("未能从 .mpp 文件中提取到有效的施工工序行")

    extracted.sort(key=lambda x: x["row_id"])
    uid_to_seq = {item["uid"]: idx + 1 for idx, item in enumerate(extracted)}

    # 3. Parse Predecessor Constraint Links (TBkndCons)
    rel_map = {0: "FF", 1: "FS", 2: "SF", 3: "SS"}
    preds_by_seq: dict[int, list[str]] = {idx + 1: [] for idx in range(len(extracted))}
    link_count = 0

    if len(cfm) >= 16 and len(cfd) >= 20:
        _, _, cf_cnt, _ = struct.unpack_from("<IIII", cfm, 0)
        c_body = len(cfm) - 16
        c_step = 10 if (c_body % 10 == 0) else next((s for s in (12, 16, 8) if c_body % s == 0), 10)
        c_slots = min(cf_cnt, c_body // c_step)
        for i in range(c_slots):
            cem = cfm[16 + i * c_step : 16 + (i + 1) * c_step]
            fl_c, off_c = struct.unpack_from("<II", cem, 0)
            if (fl_c & 0x06) != 0 or off_c + 20 > len(cfd):
                continue
            _, pred_uid, succ_uid, rel_code, lag_tenths, lag_units = struct.unpack_from("<IIIHiH", cfd, off_c)
            p_seq = uid_to_seq.get(pred_uid, 0)
            s_seq = uid_to_seq.get(succ_uid, 0)
            if p_seq <= 0 or s_seq <= 0 or p_seq == s_seq:
                continue
            rel = rel_map.get(rel_code, "FS")
            lag_div = 14400.0 if (lag_units & 0xFF) in (39, 40, 55) else 4800.0
            lag_days = int(round(lag_tenths / lag_div))
            if rel == "FS" and lag_days == 0:
                tok = f"{p_seq}"
            elif lag_days > 0:
                tok = f"{p_seq}{rel}+{lag_days}"
            elif lag_days < 0:
                tok = f"{p_seq}{rel}{lag_days}"
            else:
                tok = f"{p_seq}{rel}"
            if tok not in preds_by_seq[s_seq]:
                preds_by_seq[s_seq].append(tok)
                link_count += 1

    # 4. Assemble ScheduleTasks & preserve start-date constraints on unlinked root workfaces
    is_summary = [
        (i + 1 < len(extracted) and extracted[i + 1]["level"] > extracted[i]["level"])
        for i in range(len(extracted))
    ]
    leaf_starts = sorted(
        extracted[i]["start_date"]
        for i in range(len(extracted))
        if not is_summary[i] and extracted[i]["start_date"]
    )
    all_starts = sorted(x["start_date"] for x in extracted if x["start_date"])
    proj_start = leaf_starts[0] if leaf_starts else (all_starts[0] if all_starts else "2027-03-01")

    tasks: list[ScheduleTask] = []
    for i, item in enumerate(extracted):
        seq = i + 1
        pred_str = ", ".join(preds_by_seq[seq])
        fixed_s = ""
        if not is_summary[i] and not pred_str and item["start_date"] and item["start_date"] > proj_start:
            fixed_s = item["start_date"]
        tasks.append(
            ScheduleTask(
                seq=seq,
                name=item["name"],
                level=item["level"],
                duration=item["duration"],
                quantity=item["quantity"],
                numeric_qty=item["numeric_qty"],
                unit=item["unit"],
                predecessors=pred_str,
                fixed_start=fixed_s,
                milestone=item["milestone"],
                note=item["note"],
            )
        )

    proj = ScheduleProject(
        meta=ProjectMeta(project_name=proj_title, start_date=proj_start),
        tasks=tasks,
    )
    report = {
        "format": f"msproject-mpp ({ver_root})",
        "imported_tasks": len(tasks),
        "imported_links": link_count,
        "auto_linked_tasks": 0,
        "project_start": proj_start,
    }
    return proj, report
