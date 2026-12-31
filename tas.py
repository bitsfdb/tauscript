#!/usr/bin/env python3
"""tauscript - Rocket League UnrealScript bytecode toolkit (TAGame & friends).

  tas.py opcodes   [-o DIR]                    write opcode_map.md / opcode_map.json
  tas.py decompile PATH... [-o FILE]           decompile functions/states (Class.Func or Class)
  tas.py decompile --package TAGame -o DIR     decompile a whole package, one .tas per class
  tas.py disasm    PATH                        raw token listing with offsets
  tas.py compile   FILE.tas -o OUTDIR          compile and write patched package copies to OUTDIR
  tas.py verify    PACKAGE [--limit N] [--detailed]  decompile->compile round-trip check
"""
import argparse
import os
import sys
import struct

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

COMMON_INSTALLS = [
    r'C:\Program Files\Epic Games\rocketleague\TAGame\CookedPCConsole',
    r'C:\Program Files (x86)\Steam\steamapps\common\rocketleague\TAGame\CookedPCConsole',
]


def default_game():
    env = os.environ.get('RL_COOKED')
    if env:
        return env
    for path in COMMON_INSTALLS:
        if os.path.isdir(path):
            return path
    return None


def load_world(args):
    from model import World
    if not args.game:
        sys.exit('game directory not found: pass --game PATH or set RL_COOKED to TAGame/CookedPCConsole')
    if not os.path.isdir(args.game):
        sys.exit(f'not a directory: {args.game}')
    return World(args.game)


def resolve_targets(w, names):
    out = []
    for n in names:
        o = w.find(n)
        if o is not None and o.cls == 'Class':
            for c in w.children(o):
                if c.cls in ('Function', 'State'):
                    out.append(c)
                    if c.cls == 'State':
                        out.extend(x for x in w.children(c) if x.cls == 'Function')
            continue
        if o is None or o.cls not in ('Function', 'State'):
            sys.exit(f'not found: {n}')
        out.append(o)
    return out


def has_script(w, f):
    st = w.struct(f)
    return st is not None and st.script_disk > 0


def cmd_decompile(args):
    from decompiler import Decompiler
    w = load_world(args)
    d = Decompiler(w)
    if args.package:
        pk = w.pkgs[args.package]
        os.makedirs(args.output, exist_ok=True)
        by_class = {}
        for e in pk.exports:
            if pk.obj_class(e.index) not in ('Function', 'State'):
                continue
            f = w._export_obj(pk, e.index)
            if not has_script(w, f):
                continue
            cls = pk.obj_path(e.index).split('.')[0]
            by_class.setdefault(cls, []).append(f)
        for cls, fs in sorted(by_class.items()):
            with open(os.path.join(args.output, cls + '.tas'), 'w', encoding='utf-8') as fh:
                for f in fs:
                    fh.write(d.decompile(f)[0] + '\n')
        print(f'wrote {len(by_class)} files to {args.output}')
        return
    texts = [d.decompile(f)[0] for f in resolve_targets(w, args.paths) if has_script(w, f)]
    out = '\n'.join(texts)
    if args.output:
        with open(args.output, 'w', encoding='utf-8') as fh:
            fh.write(out)
        print(f'wrote {args.output}')
    else:
        print(out)


def cmd_disasm(args):
    from bytecode import decode
    w = load_world(args)
    for f in resolve_targets(w, args.paths):
        if not has_script(w, f):
            continue
        pk = f.pkg
        st = w.struct(f)
        print(f'; {pk.obj_path(f.index)}  mem={st.script_mem} disk={st.script_disk}')
        stmts, _, _ = decode(w.script(f))
        for s in stmts:
            dump_node(pk, s, 0)
        print()


def dump_node(pk, n, depth):
    ops = []
    for c, v in n.ops:
        if c in 'EP':
            continue
        if c == 'R':
            ops.append(f'@{pk.obj_path(v) if v else "None"}')
        elif c == 'N':
            ops.append(f"'{pk.fname(*v)}'")
        elif c in 'SJW':
            ops.append(f'0x{v:04X}')
        elif c in 'TV':
            continue
        elif c == 'C':
            ops.append('default' if v[0] == 0xFFFF else f'next=0x{v[0]:04X}')
        else:
            ops.append(repr(v))
    head = f'native {n.native}' if n.native is not None else f'{n.tok:02X} {n.name}'
    print(f'{n.mem:04X}/{n.disk:04X} ' + '  ' * depth + head + (' ' + ' '.join(ops) if ops else ''))
    for c in n.children():
        dump_node(pk, c, depth + 1)


def cmd_compile(args):
    from patcher import compile_source
    import tempfile
    import newfn
    from model import World
    with open(args.file, encoding='utf-8-sig') as fh:
        src = fh.read()
    with tempfile.TemporaryDirectory() as scratch:
        replaced, added = newfn.prepare(args.game, [src], scratch)
        w = World(args.game, replaced=replaced) if replaced else load_world(args)
        compiled = compile_source(w, src, added=added)
        write(w, compiled, args, added)


def write(w, compiled, args, added):
    from patcher import write_patched
    game = os.path.realpath(args.game)
    out = os.path.realpath(args.output)
    if out == game:
        sys.exit('refusing to overwrite the game directory; write to another folder and copy deliberately')
    os.makedirs(out, exist_ok=True)
    for pkname, repl in compiled.items():
        path = write_patched(w, {pkname: repl}, out)[0]
        print(f'wrote {path} ({len(repl)} function(s) changed)')
    if added:
        print(f'{len(added)} of them new')


def cmd_room(args):
    import newfn
    from upk import Package
    for name in ('TAGame', 'ProjectX', 'Engine'):
        path = os.path.join(args.game, name + '.upk')
        if os.path.isfile(path):
            count, free = newfn.room(Package(path))
            print(f'{name}: {len(free)} of {count} network numbers free '
                  f'(one per new function, plus one per parameter)')


def cmd_opcodes(args):
    import opmap
    w = load_world(args)
    os.makedirs(args.output, exist_ok=True)
    m = opmap.write(w, os.path.join(args.output, 'opcode_map.json'), os.path.join(args.output, 'opcode_map.md'))
    print(f"wrote opcode_map.md/json to {args.output}: {sum(1 for t in m['tokens'] if t['name'])} tokens, "
          f"{len(m['array_ops'])} array ops, {len(m['casts'])} casts, {len(m['natives'])} natives")


def cmd_verify(args):
    from decompiler import Decompiler
    from compiler import compile_body, OperatorTable
    w = load_world(args)
    ops = OperatorTable(w)
    d = Decompiler(w, ops)
    pk = w.pkgs[args.package]
    funcs = []
    for e in pk.exports:
        if pk.obj_class(e.index) != 'Function':
            continue
        f = w._export_obj(pk, e.index)
        if has_script(w, f):
            funcs.append(f)
    if args.limit:
        funcs = funcs[:args.limit]
    total = len(funcs)
    width = len(str(total))
    ok = bad = 0
    for i, f in enumerate(funcs, 1):
        nodes0, fallback0 = d.stats['nodes'], d.stats['universal']
        txt, _ = d.decompile(f)
        body = txt[txt.index('{') + 1:txt.rindex('}')]
        error = None
        try:
            b, m = compile_body(w, f, body, ops, allow_add=False)
            good = b == w.script(f) and m == w.struct(f).script_mem
        except Exception as ex:
            good = False
            error = f'{type(ex).__name__}: {ex}'
        ok += good
        bad += not good
        if args.detailed:
            nodes = d.stats['nodes'] - nodes0
            fallback = d.stats['universal'] - fallback0
            status = 'ok      ' if good else 'MISMATCH'
            line = (f'[{i:>{width}}/{total}] {status} {pk.obj_path(f.index)}  '
                    f'nodes={nodes} fallback={fallback} disk={w.struct(f).script_disk}')
            if error:
                line += f'  ({error})'
            print(line, flush=True)
        elif not good:
            print('MISMATCH', pk.obj_path(f.index), flush=True)
    print(f'{args.package}: {ok}/{ok + bad} byte-exact; fallback nodes {d.stats["universal"]}/{d.stats["nodes"]}')


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--game', default=default_game(), help='TAGame/CookedPCConsole directory (default: $RL_COOKED)')
    sp = ap.add_subparsers(dest='cmd', required=True)
    p = sp.add_parser('decompile')
    p.add_argument('paths', nargs='*')
    p.add_argument('--package')
    p.add_argument('-o', '--output')
    p.set_defaults(fn=cmd_decompile)
    p = sp.add_parser('disasm')
    p.add_argument('paths', nargs='+')
    p.set_defaults(fn=cmd_disasm)
    p = sp.add_parser('compile')
    p.add_argument('file')
    p.add_argument('-o', '--output', required=True)
    p.set_defaults(fn=cmd_compile)
    p = sp.add_parser('room', help='how many new functions fit in each package')
    p.set_defaults(fn=cmd_room)
    p = sp.add_parser('opcodes')
    p.add_argument('-o', '--output', default='.')
    p.set_defaults(fn=cmd_opcodes)
    p = sp.add_parser('verify')
    p.add_argument('package')
    p.add_argument('--limit', type=int, default=0)
    p.add_argument('--detailed', action='store_true', help='print one line per function as it is checked')
    p.set_defaults(fn=cmd_verify)
    args = ap.parse_args()
    if args.cmd == 'decompile' and not args.paths and not args.package:
        ap.error('decompile needs PATH(s) or --package')
    args.fn(args)


if __name__ == '__main__':
    main()
