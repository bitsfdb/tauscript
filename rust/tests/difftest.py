#!/usr/bin/env python3
"""Compare the Rust tool with the Python original on synthetic packages.

  difftest.py [--seeds 1,2,3] [--edits N] [--tas PATH]

Every command runs in both versions. Text output must be identical, and
patched packages must unpack to identical contents.
"""
import argparse
import os
import random
import re
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, ROOT)
sys.dont_write_bytecode = True
import compiler  # noqa: E402
import patcher  # noqa: E402
from model import World  # noqa: E402
from upk import Package, save_package  # noqa: E402

PKGS = ['Core', 'Engine', 'TAGame']
failures = 0


def report(ok, what, detail=''):
    global failures
    if not ok:
        failures += 1
        print(f'FAIL {what} {detail}', flush=True)


def run(cmd, **kw):
    env = dict(os.environ, PYTHONDONTWRITEBYTECODE='1', PYTHONIOENCODING='utf-8')
    return subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env, **kw)


def same_text(what, a, b):
    if a != b:
        la, lb = a.split(b'\n'), b.split(b'\n')
        k = next((i for i, (x, y) in enumerate(zip(la, lb)) if x != y), min(len(la), len(lb)))
        report(False, what, f'line {k + 1}\n  python: {la[k:k + 1]}\n  rust:   {lb[k:k + 1]}')


def contents(path):
    """Everything in a package that must match, without the compressed layout."""
    p = Package(path)
    first = min(c[0] for c in p.chunks)
    hdr = bytearray(p.data[:first])
    return dict(header=bytes(hdr[:8]) + bytes(hdr[12:]), size=p.total_header_size, body=bytes(p.data[first:]),
                chunks=[(c[0], c[1], c[4]) for c in p.chunks])


NEW = ['    LogInternal("x" $ string(self), \'BrandNew{n}\', _);', '    NeverHeardOf{n}(5, 1.5);',
       '    #ObjectConst(@Engine.Actor.GetPhysicsName);', '    @Actor.GetPhysicsName();',
       '    I = int("12") + 3 * -4;', '    F = 1e3 + 2.5f;', '    // comment } {{ "\n    /* more */ B = !B && I == 0x1F;',
       '    I++;', '    ++I;', '    B = (B) ? false : true;', '    Obj = Car_TA(Dyn);', '    V.X = float(I);',
       '    List[2] = List.Length;', '    S = "\\x41\\u6f22";', '    S = u"\\u6f22\\n";', '    goto Nowhere;',
       '    Tag{n}Label:\n    goto Tag{n}Label;', '    rv(I) = 5;', '    I = 99999999999;', '    I = ;', '    S = "open;',
       "    'loose';", '    Dyn = Class\'Engine.Actor\';', '    Dyn = Class\'No.Such\';', '    I = 5b + 5q;', '    #Nope(1);',
       '    #DynArray.AddItem(List, _, [5]);', '    #Switch(@Car_TA, 4, I);', '    #Let(I);', '    F = asfloat(0xffffffff);',
       '    virtual Foo{n}(1, _);', '    global.Bar{n}();', '    default.Count2 = 4;', '    MaxInt;', '    self.Count2 = 5;',
       '    self?.Owner2.Owner2.Count2 = 5;', '    B = Owner2.bActive2;', '    @#99999;', '    #NameConst(\'Foo\'#7);',
       '    F = 1e99;', '    I = 5 5;', '    return implicit;', '    return I;', '    iterpop;', '    é = 5;', '    V = vect(1, 2.5, -3);',
       '    __Event2__Delegate += Event2;', '    Event2 = none;', '    rot(1, 2, 99999999999);', '    Clicker2.Click(2);']


def edit(text, rng, n):
    """Change one decompiled function's body."""
    head, body = text.split('\n{\n', 1)
    lines = body.rstrip()[:-1].rstrip('\n').split('\n')
    for _ in range(rng.randrange(1, 4)):
        k = rng.randrange(len(lines) + 1)
        x = rng.random()
        if x < 0.6:
            lines.insert(k, rng.choice(NEW).replace('{n}', str(n)))
        elif x < 0.75 and k < len(lines):
            del lines[k]
        elif k < len(lines):
            toks = re.findall(r'\w+|\W', lines[k])
            if toks:
                i, j = rng.randrange(len(toks)), rng.randrange(len(toks))
                if x < 0.9:
                    toks[i], toks[j] = toks[j], toks[i]
                else:
                    del toks[i]
                lines[k] = ''.join(toks)
    return head + '\n{\n' + '\n'.join(lines) + '\n}\n'


def test_edits(tas, game, tmp, rng, count, tally):
    texts = {}
    for p in PKGS[1:]:
        d = os.path.join(tmp, 'rs', p)
        for f in sorted(os.listdir(d)):
            with open(os.path.join(d, f), encoding='utf-8') as fh:
                src = fh.read()
            for m in re.finditer(r'(?:^//[^\n]*\n)*^(?:function|state) ([\w.]+)\n\{\n.*?^\}\n', src, re.M | re.S):
                texts[m.group(1)] = m.group(0)
    names = sorted(texts)
    for n in range(count):
        picked = rng.sample(names, rng.choice([1, 1, 1, 3]))
        src = '\n'.join(edit(texts[k], rng, n) for k in picked)
        file, a, b = (os.path.join(tmp, x) for x in ('edit.tas', 'ea', 'eb'))
        with open(file, 'w', encoding='utf-8', newline='\n') as fh:
            fh.write(src)
        for d in (a, b):
            os.makedirs(d, exist_ok=True)
            for f in os.listdir(d):
                os.remove(os.path.join(d, f))
        w = World(game)
        compiler._force.clear()
        try:
            patcher.write_patched(w, patcher.compile_source(w, src), a)
            err = None
        except Exception as e:  # any failure at all counts as a rejection
            err = f'{type(e).__name__}: {e}'
        r = run([tas, '--game', game, 'compile', file, '-o', b])
        rust = r.stderr.decode().strip()
        if r.returncode not in (0, 1) or 'panicked' in rust:
            report(False, 'edit crashed', f'{rust}\n{src}')
        elif (err is None) != (r.returncode == 0):
            report(False, 'edit accepted by one version only', f'\n  python: {err}\n  rust: {rust}\n{src}')
        elif err is None:
            tally['compiled'] += 1
            report(os.listdir(a) and sorted(os.listdir(a)) == sorted(os.listdir(b)), 'edit wrote different files')
            for f in os.listdir(a):
                ca, cb = contents(os.path.join(a, f)), contents(os.path.join(b, f))
                for k in ca:
                    report(ca[k] == cb[k], f'edit {k} differs in {f}', f'\n{src}')
        else:
            tally['rejected'] += 1


def test_seed(tas, seed, edits):
    rng = random.Random(seed)
    tally = dict(compiled=0, rejected=0)
    py = [sys.executable, os.path.join(ROOT, 'tas.py')]
    with tempfile.TemporaryDirectory() as tmp:
        game = os.path.join(tmp, 'game')
        os.environ['TAUSCRIPT_CACHE'] = os.path.join(tmp, 'cache')
        r = run([sys.executable, os.path.join(HERE, 'gen_packages.py'), game, '--seed', str(seed)])
        if r.returncode:
            return report(False, 'generator', r.stderr.decode())
        for p in PKGS:
            for args in (['verify', p, '--detailed'], ['verify', p, '--limit', '5']):
                a, b = run(py + ['--game', game] + args), run([tas, '--game', game] + args)
                report(a.returncode == b.returncode == 0, f'{args} exit code', a.stderr.decode()[-300:] + b.stderr.decode())
                # Mismatch reasons are worded differently.
                strip = lambda t: re.sub(rb'(MISMATCH .*disk=\d+)  \(.*', rb'\1', t)  # noqa: E731
                same_text(f'seed {seed} {args}', strip(a.stdout), strip(b.stdout))
            for out, tool in (('py', py), ('rs', [tas])):
                r = run(tool + ['--game', game, 'decompile', '--package', p, '-o', os.path.join(tmp, out, p)])
                report(r.returncode == 0, f'decompile {p} {out}', r.stderr.decode()[-300:])
            da, db = os.path.join(tmp, 'py', p), os.path.join(tmp, 'rs', p)
            report(sorted(os.listdir(da)) == sorted(os.listdir(db)), f'decompile {p} files')
            for f in os.listdir(da):
                with open(os.path.join(da, f), 'rb') as x, open(os.path.join(db, f), 'rb') as y:
                    same_text(f'seed {seed} decompile {p}/{f}', x.read(), y.read())
        for args in (['decompile', 'car_ta', 'Object.IsA'], ['disasm', 'Actor', 'Car_TA', 'Object', 'Copy0_TA']):
            a, b = run(py + ['--game', game] + args), run([tas, '--game', game] + args)
            report(a.returncode == b.returncode == 0, f'{args} exit code', a.stderr.decode()[-300:] + b.stderr.decode())
            same_text(f'seed {seed} {args}', a.stdout, b.stdout)
        for out, tool in (('op_py', py), ('op_rs', [tas])):
            r = run(tool + ['--game', game, 'opcodes', '-o', os.path.join(tmp, out)])
            report(r.returncode == 0, f'opcodes {out}', r.stderr.decode()[-300:])
        for f in ('opcode_map.json', 'opcode_map.md'):
            with open(os.path.join(tmp, 'op_py', f), 'rb') as x, open(os.path.join(tmp, 'op_rs', f), 'rb') as y:
                same_text(f'seed {seed} {f}', x.read(), y.read())
        # Recompiling untouched source changes nothing, so the copy equals the original file.
        same = os.path.join(tmp, 'same')
        r = run([tas, '--game', game, 'compile', os.path.join(tmp, 'rs', 'Core', 'Object.tas'), '-o', same])
        if r.returncode == 0:
            with open(os.path.join(same, 'Core.upk'), 'rb') as x, open(os.path.join(game, 'Core.upk'), 'rb') as y:
                report(x.read() == y.read(), 'unchanged package is not byte-identical')
            tally['unchanged'] = 'ok'
        test_edits(tas, game, tmp, rng, edits, tally)
    print(f'seed {seed}: {tally}', flush=True)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--seeds', default='1,2,3')
    ap.add_argument('--edits', type=int, default=40)
    ap.add_argument('--tas', default=os.path.join(ROOT, 'rust', 'target', 'release', 'tas'))
    a = ap.parse_args()
    for s in a.seeds.split(','):
        test_seed(os.path.abspath(a.tas), int(s), a.edits)
    print('all identical' if not failures else f'{failures} differences')
    sys.exit(bool(failures))


if __name__ == '__main__':
    main()
