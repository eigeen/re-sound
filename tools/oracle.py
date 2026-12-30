"""用 wwiser 核对本库的对象定义：同样的字节，两边读出的字段名、顺序和数值必须一致。

用法：oracle_cases N > cases.txt；python tools/oracle.py <wwiser 仓库> cases.txt
"""
import collections, io, logging, struct, sys

sys.path.insert(0, sys.argv[1])
from wwiser.parser import wdefs, wio, wmodel, wparser, wparser_cls

logging.disable(logging.CRITICAL)
WIDTH = {"u8": 1, "s8": 1, "u16": 2, "s16": 2, "u64": 8, "s64": 8, "d64": 8}


def leaves(node, out, data, big):
    """按原始位取值，避免比较浮点或 -1 的显示值。"""
    for child in node.get_children() or []:
        if isinstance(child, wmodel.NodeField):
            ty, at = child.get_attr("type"), child.get_attr("offset")
            if ty=="stz":
                value = data.index(0,at)-at+1
            elif ty=="str":
                value = len(child.value().encode("utf-8"))
            elif ty in ("gap", "var"):
                value = child.value()
            else:
                value = int.from_bytes(data[at : at + WIDTH.get(ty, 4)], "big" if big else "little")
            out.append((at, f"{child.get_name()}={value}"))
        elif not isinstance(child, wmodel.NodeSkip):
            leaves(child, out, data, big)


bad = 0
stats = collections.Counter()
covered = set()
for line in open(sys.argv[2]):
    version, big, feedback, kind, state, hexdata, *rest = line.rstrip("\n").split(" ")
    if state == "var":  # 本库有意不接受非标准写法的变长数，原字节照样保留
        continue
    version, big, kind, data = int(version), big == "1", int(kind), bytes.fromhex(hexdata)
    file = io.BytesIO(data)
    file.name = "case"
    reader = wio.FileReader(file)
    reader.set_endian(big)
    root = wmodel.NodeRoot(reader, version)
    root.set_feedback(feedback == "1")
    wdefs.setup(version)
    wparser_cls.setup()
    obj = root.node("item")
    obj.omax(len(data))
    try:
        wparser.get_hirc_dispatch(obj)[kind](obj)
        theirs = "ok" if reader.current() == len(data) else "tail"
    except (wmodel.ParseError, wio.ReaderError, ValueError, struct.error):
        theirs = "stop"
    out = []
    leaves(root, out, data, big)
    out = [name for _, name in sorted(out, key=lambda x: x[0])]
    mine = [f for f in " ".join(rest).split(";") if f and not f.startswith("padding=")]
    # 数量明显越界时两边停下的位置不同，因此失败的用例只比较都读到的部分。
    n = min(len(mine), len(out)) if state == "stop" else None
    same = mine[:n] == out[:n]
    stats[version, kind,state] += 1
    if state=="ok": covered.add((version,kind,big))
    if state != theirs or not same:
        bad += 1
        if bad <= 12:
            i = next((i for i, (a, b) in enumerate(zip(mine, out)) if a != b), min(len(mine), len(out)))
            print(f"v{version} kind={kind} big={big} {state}/{theirs} field {i}: ours {mine[i:i+3]} wwiser {out[i:i+3]}")
total = sum(stats.values())
read = sum(n for (_, _, s), n in stats.items() if s != "stop")
print(f"cases {total}, complete or trailing {read}, versions {len({v for v, _, _ in stats})}, kinds {len({k for _,k,_ in stats})}, mismatched {bad}")
print(f"complete version/kind/endian combinations: {len(covered)}/1104")
sys.exit(bad > 0 or len(covered)!=1104)
