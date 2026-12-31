import re
import struct
from upk import save_package
from compiler import compile_body, OperatorTable

_BLOCK = re.compile(r'^(?:new\s+)?(function|state)\s+([A-Za-z0-9_.]+)(?:\s+like\s+[A-Za-z0-9_.]+)?\s*\{', re.M)


def split_units(src):
    """Split a .tas source file into (kind, path, body) units."""
    units = []
    for m in _BLOCK.finditer(src):
        depth = 0
        i = m.end() - 1
        in_str = None
        j = i
        while j < len(src):
            c = src[j]
            if in_str:
                if c == '\\':
                    j += 2
                    continue
                if c == in_str:
                    in_str = None
            elif c in '"\'':
                in_str = c
            elif c == '/' and src.startswith('//', j):
                j = src.find('\n', j)
                if j < 0:
                    j = len(src)
                continue
            elif c == '{':
                depth += 1
            elif c == '}':
                depth -= 1
                if depth == 0:
                    break
            j += 1
        units.append((m.group(1), m.group(2), src[i + 1:j]))
    return units


def build_export(world, func, script, mem):
    pk = func.pkg
    st = world.struct(func)
    e = pk.exports[func.index - 1]
    old = pk.export_data(e)
    head = bytearray(old[:st.script_off])
    struct.pack_into('<ii', head, st.script_off - 8, mem, len(script))
    tail = old[st.script_off + st.script_disk:]
    return bytes(head) + script + tail


def compile_source(world, src, optable=None, added=()):
    """Compile every function/state unit in src. Returns {pkgname: {export_index: bytes}}.

    Units whose compiled export data is identical to the original are left out.
    """
    optable = optable or OperatorTable(world)
    out = {}
    for kind, path, body in split_units(src):
        func = world.find(path)
        if func is None:
            for pk in world.pkgs.values():
                for ex in pk.exports:
                    if pk.obj_path(ex.index).lower() == path.lower():
                        func = world._export_obj(pk, ex.index)
                        break
                if func:
                    break
        if func is None or func.cls not in ('Function', 'State'):
            raise ValueError(f'{path}: no such function/state')
        script, mem = compile_body(world, func, body, optable)
        blob = build_export(world, func, script, mem)
        repl = out.setdefault(func.pkg.short, {})
        if path.lower() in added or blob != func.pkg.export_data(func.pkg.exports[func.index - 1]):
            repl[func.index] = blob
    return out


def write_patched(world, compiled, out_dir):
    import os
    written = []
    for pkname, repl in compiled.items():
        pk = world.pkgs[pkname]
        dst = os.path.join(out_dir, os.path.basename(pk.path))
        save_package(pk, dst, repl)
        written.append(dst)
    return written
