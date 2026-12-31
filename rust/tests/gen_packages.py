#!/usr/bin/env python3
"""Generate synthetic Rocket League style script packages for testing.

  gen_packages.py OUTDIR [--seed N] [--funcs N] [--copies N] [--bulk MB]

The packages use the real container format (encrypted header, zlib chunks) and
hold made-up classes whose functions are random bytecode. No game data is used.
"""
import argparse
import os
import random
import struct
import sys
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
sys.path.insert(0, ROOT)
sys.dont_write_bytecode = True
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes  # noqa: E402
from keys import PACKAGE_KEY  # noqa: E402
from bytecode import Node  # noqa: E402
from compiler import Assembler, OperatorTable, Parser, Scope, mk, mk_native, mark_modify, chain_has_context  # noqa: E402
import compiler  # noqa: E402
from model import World  # noqa: E402
from opcodes import ARRAY_OPS, TOKENS  # noqa: E402

i32 = lambda *v: struct.pack(f'<{len(v)}i', *v)  # noqa: E731


def fstr(s):
    if all(ord(c) < 256 for c in s):
        return i32(len(s) + 1) + s.encode('latin-1') + b'\0'
    w = s.encode('utf-16le')
    return i32(-(len(w) // 2 + 1)) + w + b'\0\0'


class Pkg:
    """A package under construction. Objects are declared first and serialized last."""

    def __init__(self, name):
        self.name = name
        self.names, self.name_ids = [], {}
        self.imports, self.import_ids = [], {}
        self.exports = []

    def nm(self, s, num=0):
        if s not in self.name_ids:
            self.name_ids[s] = len(self.names)
            self.names.append(s)
        return i32(self.name_ids[s], num)

    def add(self, cls, name, outer=0, num=0, **kw):
        self.exports.append(dict(cls=cls, name=name, num=num, outer=outer, kids=[], sup=0, **kw))
        n = len(self.exports)
        if outer:
            self.exports[outer - 1]['kids'].append(n)
        return n

    def imp(self, cls_pkg, cls, outer, name):
        key = (cls, outer, name.lower())
        if key not in self.import_ids:
            self.imports.append((cls_pkg, cls, outer, name))
            self.import_ids[key] = -len(self.imports)
        return self.import_ids[key]

    def imp_obj(self, src, idx):
        """Import export `idx` of package `src`, with its outers."""
        e = src.exports[idx - 1]
        outer = self.imp_obj(src, e['outer']) if e['outer'] else self.imp('Core', 'Package', 0, src.name)
        return self.imp('Core', e['cls'], outer, e['name'])

    def data(self, i, scripts):
        e = self.exports[i - 1]
        cls = e['cls']
        nxt = self.next.get(i, 0)
        if cls.endswith('Property'):
            d = i32(i, 0, 0, nxt, 1) + struct.pack('<Q', e['flags']) + self.nm('None') + i32(0)
            if e['flags'] & 0x20:
                d += b'\7\0'
            return d + fstr(e.get('extra', '')) + i32(*e.get('refs', ()))
        if cls in ('Class', 'ScriptStruct', 'State', 'Function'):
            script, mem = scripts.get((self.name, i), (b'\x4c', 1) if cls == 'Function' else (b'', 0))
            head = i32(i) if cls == 'Class' else i32(i, 0, 0)
            d = head + i32(nxt, e['sup'], 0, e['kids'][0] if e['kids'] else 0, 0, 1, 2, mem, len(script)) + script
            if cls == 'Function':
                d += struct.pack('<HBQ', e.get('native', 0), e.get('prec', 0), e['flags'])
                if e['flags'] & 0x40:
                    d += b'\3\0'
                return d + self.nm(e.get('friendly', e['name']))
            return d + b'\0' * 24
        return i32(i, 0, 0, nxt) + e.get('raw', b'')

    def write(self, path, scripts, rng, esize=36, chunk=0x60000, block=0x20000):
        self.next = {a: b for e in self.exports for a, b in zip(e['kids'], e['kids'][1:])}
        blobs = [self.data(i, scripts) for i in range(1, len(self.exports) + 1)]
        cls_ids = {}
        for e in self.exports:
            if e['cls'] != 'Class':
                cls_ids[e['cls']] = self.imp('Core', 'Class', self.imp('Core', 'Package', 0, 'Core'), e['cls'])
        imps = b''.join(self.nm(a) + self.nm(b) + i32(o) + self.nm(n) for a, b, o, n in self.imports)
        for e in self.exports:
            self.nm(e['name'])
        names = b''.join(fstr(n) + struct.pack('<Q', 0x7001000000000 + (k % 5 == 0)) for k, n in enumerate(self.names))

        def summary(no, eo, io, dep, ths, garbage, info):
            s = struct.pack('<IHHi', 0x9E2A83C1, 868, 34, ths) + fstr('None') + struct.pack('<I', 1)
            s += i32(len(self.names), no, len(self.exports), eo, len(self.imports), io, dep, dep, 0, 0, 0)
            s += b'G' * 16 + i32(2, 1, 1, 0, len(self.exports), len(self.names), 0)
            s += i32(10897, 136, 1, 0) + i32(77) + i32(1) + fstr('Extra') + i32(1) + b'T' * 20 + i32(2, 5, 6)
            return s + i32(garbage, info, block)

        def table(base):
            rows, off = [], base
            for e, b in zip(self.exports, blobs):
                out = i32(cls_ids.get(e['cls'], 0), e['sup'], e['outer']) + self.nm(e['name'], e['num']) + i32(0)
                out += struct.pack('<Qiq', 7, len(b), off) + struct.pack('<I', 0)
                net = [1, 2] if e['cls'] == 'Class' else []
                out += i32(len(net), *net) + b'\0' * 16 + i32(0)
                off += len(b)
                rows.append(out)
            return b''.join(rows)

        no = len(summary(*[0] * 7))
        io = no + len(names)
        eo = io + len(imps)
        dep = eo + len(table(0))
        first = dep + 4 * len(self.exports)
        body = b''.join(blobs)
        n = -(-len(body) // chunk)
        garbage = rng.randrange(16, 400)
        ths = first + 4 + esize * n + garbage
        comp, tab = [], i32(n)
        co = ths
        for k in range(n):
            piece = body[k * chunk:(k + 1) * chunk]
            bl = [(zlib.compress(piece[o:o + block]), len(piece[o:o + block])) for o in range(0, len(piece), block)]
            c = struct.pack('<IIII', 0x9E2A83C1, block, sum(len(b) for b, _ in bl), len(piece))
            c += b''.join(struct.pack('<II', len(b), u) for b, u in bl) + b''.join(b for b, _ in bl)
            tab += struct.pack('<qiqi', first + k * chunk, len(piece), co, len(c)) + b'\0' * (esize - 24)
            co += len(c)
            comp.append(c)
        plain = names + imps + table(first) + b'\0' * (4 * len(self.exports)) + tab + rng.randbytes(garbage)
        enc = (ths - garbage - no + 15) & ~15
        e = Cipher(algorithms.AES(PACKAGE_KEY), modes.ECB()).encryptor()
        with open(path, 'wb') as f:
            f.write(summary(no, eo, io, dep, ths, garbage, first - no) + e.update(plain[:enc]) + plain[enc:])
            f.writelines(comp)


PRIMS = {'int': 'IntProperty', 'float': 'FloatProperty', 'bool': 'BoolProperty', 'string': 'StrProperty',
         'name': 'NameProperty', 'byte': 'ByteProperty', 'qword': 'QWordProperty', 'sqword': 'SQWordProperty'}


def declare(copies, bulk):
    """Declare the classes of all packages."""
    core, engine, ta = Pkg('Core'), Pkg('Engine'), Pkg('TAGame')
    known = {}

    def ref(pk, key):
        src, idx = known[key]
        return idx if src is pk else pk.imp_obj(src, idx)

    def prop(pk, outer, name, ty, flags=0, num=0):
        if ty in PRIMS:
            refs = () if ty != 'byte' else (0,)
            return pk.add(PRIMS[ty], name, outer, num, flags=flags, refs=refs)
        kind, _, arg = ty.partition(':')
        if kind == 'array':
            i = pk.add('ArrayProperty', name, outer, num, flags=flags)
            inner = prop(pk, i, name, arg)
            pk.exports[i - 1]['kids'] = []
            pk.exports[i - 1]['refs'] = (inner,)
            return i
        cls = {'object': 'ObjectProperty', 'component': 'ComponentProperty', 'interface': 'InterfaceProperty',
               'class': 'ClassProperty', 'struct': 'StructProperty', 'enum': 'ByteProperty',
               'delegate': 'DelegateProperty', 'map': 'MapProperty'}[kind]
        r = ref(pk, arg) if arg else 0
        refs = {'class': (ref(pk, 'Object'), 0, 0, r), 'map': ()}.get(kind, (r,))
        return pk.add(cls, name, outer, num, flags=flags, refs=refs)

    def func(pk, outer, name, params, ret=None, flags=0x20002, locs=(), **kw):
        f = pk.add('Function', name, outer, flags=flags, **kw)
        for p in params:
            n, ty, *fl = p
            prop(pk, f, n, ty, 0x80 | (fl[0] if fl else 0))
        if ret:
            prop(pk, f, 'ReturnValue', ret, 0x580)
        for n, ty in locs:
            prop(pk, f, n, ty)
        return f

    def struct_(pk, outer, name, fields):
        s = pk.add('ScriptStruct', name, outer, flags=0)
        known[name] = (pk, s)
        for n, ty in fields:
            prop(pk, s, n, ty)
        return s

    # Core.Object
    o = core.add('Class', 'Object')
    known['Object'] = (core, o)
    struct_(core, o, 'Vector', [('X', 'float'), ('Y', 'float'), ('Z', 'float')])
    struct_(core, o, 'Rotator', [('Pitch', 'int'), ('Yaw', 'int'), ('Roll', 'int')])
    struct_(core, o, 'UniqueNetId', [('Uid', 'qword'), ('bValid', 'bool')])
    core.add('Const', 'MaxInt', o, raw=fstr('0x7fffffff'))
    known['EFoo'] = (core, core.add('Enum', 'EFoo', o))
    prop(core, o, 'ObjectFlags', 'int', 0x20)
    prop(core, o, 'Name', 'name')
    prop(core, o, 'Outer', 'object:Object')
    known['Class'] = (core, core.add('Class', 'Class'))
    idx = [0x70]

    def native(name, sym, params, ret, flags, prec=20):
        idx[0] += 1 if idx[0] != 0xff else 0x20
        func(core, o, name, params, ret, flags | 0x2401, native=idx[0], prec=prec, friendly=sym)

    for sym, nm in (('+', 'Add'), ('-', 'Subtract'), ('*', 'Multiply'), ('/', 'Divide')):
        for ty in ('int', 'float', 'qword'):
            t = ty.capitalize()
            native(f'{nm}_{t}{t}', sym, [('A', ty), ('B', ty)], ty, 0x1000)
        native(f'{nm}Equal_IntInt', sym + '=', [('A', 'int', 0x100), ('B', 'int')], 'int', 0x1000, 34)
    for sym, nm in (('<', 'Less'), ('>', 'Greater'), ('==', 'EqualEqual'), ('!=', 'NotEqual')):
        for ty in ('int', 'float', 'string', 'name', 'object:Object', 'bool'):
            t = ty.split(':')[0].capitalize()
            native(f'{nm}_{t}{t}', sym, [('A', ty), ('B', ty)], 'bool', 0x1000, 24)
    native('AndAnd_BoolBool', '&&', [('A', 'bool'), ('B', 'bool', 0x20000)], 'bool', 0x1000, 30)
    native('OrOr_BoolBool', '||', [('A', 'bool'), ('B', 'bool', 0x20000)], 'bool', 0x1000, 32)
    native('Concat_StrStr', '$', [('A', 'string'), ('B', 'string')], 'string', 0x1000, 40)
    native('At_StrStr', '@', [('A', 'string'), ('B', 'string')], 'string', 0x1000, 40)
    native('Add_VectorVector', '+', [('A', 'struct:Vector'), ('B', 'struct:Vector')], 'struct:Vector', 0x1000)
    native('Dot_VectorVector', 'Dot', [('A', 'struct:Vector'), ('B', 'struct:Vector')], 'float', 0x1000)
    native('Not_PreBool', '!', [('A', 'bool')], 'bool', 0x1010, 0)
    native('Subtract_PreInt', '-', [('A', 'int')], 'int', 0x1010, 0)
    native('Subtract_PreFloat', '-', [('A', 'float')], 'float', 0x1010, 0)
    native('AddAdd_PreInt', '++', [('A', 'int', 0x100)], 'int', 0x1010, 0)
    native('AddAdd_Int', '++', [('A', 'int', 0x100)], 'int', 0x1000, 0)
    native('LogInternal', 'LogInternal', [('S', 'string'), ('Tag', 'name', 0x10)], None, 0)
    native('GetFuncName', 'GetFuncName', [], 'name', 0)
    native('Rand', 'Rand', [('Max', 'int')], 'int', 0)
    func(core, o, 'IsA', [('ClassName', 'name')], 'bool', 0x20402)
    func(core, o, 'StaticHelper', [('X', 'int'), ('Out', 'float', 0x100)], 'object:Object', 0x22003)

    members = [('Count', 'int'), ('Speed', 'float'), ('bActive', 'bool'), ('Title', 'string'), ('Tag', 'name'),
               ('Mode', 'enum:EFoo'), ('Big', 'qword'), ('Signed', 'sqword'), ('Location', 'struct:Vector'),
               ('Rotation', 'struct:Rotator'), ('Id', 'struct:UniqueNetId'), ('Numbers', 'array:int'),
               ('Points', 'array:struct:Vector'), ('Flags', 'array:bool')]

    def cls(pk, name, sup, extra=(), sfx=''):
        c = pk.add('Class', name)
        known[name] = (pk, c)
        pk.exports[c - 1]['sup'] = ref(pk, sup)
        for n, ty in members:
            prop(pk, c, n + sfx, ty, 0x20 if n == 'Count' else 0)
        for n, ty in extra:
            prop(pk, c, n, ty)
        return c

    def methods(pk, c, name, sfx, n):
        d = func(pk, c, f'Event{sfx}', [('Who', f'object:{name}'), ('Value', 'int')], None, 0x120002)
        known[f'Event{sfx}'] = (pk, d)
        prop(pk, c, f'__Event{sfx}__Delegate', f'delegate:Event{sfx}')
        prop(pk, c, f'Others{sfx}', f'array:object:{name}')
        prop(pk, c, f'Owner{sfx}', f'object:{name}')
        prop(pk, c, f'Kind{sfx}', f'class:{name}')
        locs = [('I', 'int'), ('F', 'float'), ('B', 'bool'), ('S', 'string'), ('V', 'struct:Vector'),
                ('Obj', f'object:{name}'), ('List', 'array:int'), ('Q', 'qword'), ('Dyn', 'object:Object')]
        rets = [None, 'int', 'bool', 'float', 'string', 'struct:Vector', f'object:{name}']
        for k in range(n):
            flags = [0x20002, 0x20003, 0x22003, 0x20142, 0x20802, 0x420103][k % 6]
            params = [('P', 'int'), ('OutV', 'struct:Vector', 0x100), ('Opt', 'object:Object', 0x10),
                      ('OutI', 'int', 0x110), ('Any', 'map')][:k % 6]
            func(pk, c, f'Func{sfx}{k}', params, rets[k % 7], flags, locs)
        s = pk.add('State', f'Moving{sfx}', c, flags=0)
        func(pk, s, f'Func{sfx}1', [('P', 'int')], 'int', 0x20002, locs)
        func(pk, s, f'BeginState{sfx}', [], None, 0x20802, locs)

    iface = engine.add('Class', 'Clickable')
    known['Clickable'] = (engine, iface)
    engine.exports[iface - 1]['sup'] = ref(engine, 'Object')
    func(engine, iface, 'Click', [('Times', 'int')], 'bool', 0x20002)
    actor = cls(engine, 'Actor', 'Object', [('Clicker', 'interface:Clickable'), ('Comp', 'component:Object')])
    methods(engine, actor, 'Actor', '', 10)
    func(engine, actor, 'GetPhysicsName', [], 'string', 0x20003)
    clo = ta.add('Class', '__Car_Closure')
    known['__Car_Closure'] = (ta, clo)
    ta.exports[clo - 1]['sup'] = ref(ta, 'Object')
    prop(ta, clo, 'Captured', 'int')
    prop(ta, clo, 'bCaptured', 'bool')
    car = cls(ta, 'Car_TA', 'Actor', [('Closure', 'object:__Car_Closure'), ('Näme', 'int')], '2')
    prop(ta, car, 'Wheel', 'int', num=3)
    methods(ta, car, 'Car_TA', '2', 10)
    for k in range(copies):
        c = cls(ta, f'Copy{k}_TA', 'Car_TA', (), f'C{k}')
        methods(ta, c, f'Copy{k}_TA', f'C{k}', 24)
    ta.nm('Ünïcode'), ta.nm("it's"), ta.nm('漢字'), ta.nm('NewName'), ta.nm('Foo_12')
    # Import most of what other packages define, so random code can refer to it.
    for pk, srcs in ((engine, [core]), (ta, [core, engine])):
        for src in srcs:
            for i, e in enumerate(src.exports, 1):
                if e['name'] not in ('GetPhysicsName', 'MaxInt') and e['cls'] != 'Enum':
                    pk.imp_obj(src, i)
    rng = random.Random(5)
    for k in range(bulk):
        words = b''.join(rng.randbytes(7) + bytes(9) for _ in range(65536))
        ta.add('ByteData', f'Bulk{k}', raw=words)
    return [core, engine, ta]


class CodeGen:
    """Random statements for one function, mostly well typed."""

    def __init__(self, world, func, ops, rng):
        self.w, self.r = world, rng
        self.s = Scope(world, func)
        self.p = Parser(self.s, '', ops)
        self.by_ret = {}
        for idx, f in world.natives.items():
            self.by_ret.setdefault(self.s.func_ret_type(f).kind, []).append((idx, f))
        self.vars = {}
        for scope in (self.s.members(self.s.cls), self.s.locals):
            for name, o in scope.items():
                if o.cls.endswith('Property'):
                    self.vars.setdefault(self.s.prop_type(o).kind, []).append(o)
        self.pkg = func.pkg

    def finish(self, n, slot='value'):
        if self.r.random() < 0.03:
            return n
        if slot == 'lvalue':
            mark_modify(n)
        return mk(0x5E, n) if slot == 'value' and n.tok != 0x5E and chain_has_context(n) else n

    def var(self, o):
        try:
            return self.p.ident(o.name) if self.s.lookup(o.name) is o else self.p.var_node(0x01, o)
        except compiler.CompileError:
            return mk(0x0B)

    def member_of(self, base, kind, d):
        """base.member with the wanted type, or None."""
        t = self.p.typer.of(base)
        if t.obj is None or t.kind not in ('object', 'class', 'struct', 'interface'):
            return None
        found = [o for o in self.s.members(t.obj).values()
                 if (o.cls.endswith('Property') and self.s.prop_type(o).kind == kind)
                 or (o.cls == 'Function' and t.kind != 'struct' and self.s.func_ret_type(o).kind == kind
                     and not o.name.startswith(('Less', 'Gre')))]
        if not found:
            return None
        o = self.r.choice(found)
        try:
            if t.kind == 'struct':
                e = mk(0x35, self.s.ref(o), self.s.ref(self.w.resolve(o.pkg, o.outer)), 0, 0, base)
                return mk(0x2D, e) if o.cls == 'BoolProperty' else e
            if o.cls == 'Function':
                params, ret = self.w.func_params(o)
                args = self.args(params, d)
                st = self.w.struct(o)
                field = (mk_native(st.native, args) if st.native else mk(0x1C, self.s.ref(o), args)
                         if st.func_flags & 1 else mk(0x1B, self.p.name_tuple(o.name), args))
                rref = self.s.ref(ret)
            else:
                field = self.p.var_node(0x01, o)
                rref = self.s.ref(o)
                if self.w.resolve(o.pkg, o.outer).name.startswith('__'):
                    rref = 0
        except compiler.CompileError:
            return None
        if t.kind == 'interface':
            base = mk(0x4A, base)
        return mk(0x12 if t.kind == 'class' else 0x19, int(self.r.random() < 0.1), base, None, rref, 0, field)

    def args(self, params, d):
        out = []
        for p in params:
            pi = self.w.prop(p)
            if pi.flags & 0x10 and self.r.random() < 0.5:
                out.append(mk(0x48))
            else:
                slot = 'lvalue' if pi.flags & 0x100 else 'value'
                out.append(self.finish(self.expr(self.s.prop_type(p).kind, d - 1, slot == 'lvalue'), slot))
        return out

    def const(self, kind):
        r = self.r
        if kind == 'int':
            v = r.choice([0, 1, 2, 77, 255, 256, -1, -500, 2**31 - 1, -2**31, r.randrange(-10**6, 10**6)])
            return mk(0x25) if v == 0 else mk(0x26) if v == 1 else mk(0x2C, v) if 0 < v < 256 else mk(0x1D, v)
        if kind == 'float':
            bits = r.choice([0, 0x80000000, 0x3f800000, 0x3dcccccd, 0x7f800000, 0x7fc00000, 0x501502f9, 0x358637bd,
                             r.getrandbits(32)])
            if bits & 0x7fc00000 == 0x7f800000 and bits & 0x7fffff:
                bits |= 0x400000  # Python cannot carry signalling NaNs
            return mk(0x1E, struct.unpack('<f', struct.pack('<I', bits))[0])
        if kind == 'string':
            s = r.choice(['', 'hello', 'a "quoted" \\ one', "it's", 'tab\tnew\nline\r', 'caf\xe9 \x01\x7f\xa0\xad', '-- ;', '{ }'])
            return mk(0x34, s + r.choice(['', '漢字', 'Ω\u200b'])) if r.random() < 0.2 else mk(0x1F, s)
        if kind == 'name':
            return mk(0x21, (r.randrange(len(self.pkg.names)), r.choice([0, 0, 0, 1, 4])))
        if kind == 'bool':
            return mk(r.choice([0x27, 0x28]))
        if kind == 'byte':
            return mk(0x24, r.randrange(256))
        if kind == 'qword':
            return mk(0x59, r.choice([0, 5, -3, 2**62]))
        if kind == 'sqword':
            return mk(0x60, r.choice([0, 5, -3, -2**62]))
        if kind == 'struct':
            return r.choice([mk(0x23, 1.0, -2.5, 0.0), mk(0x22, 0, -16384, 99)])
        if kind == 'class':
            return mk(0x20, r.choice([e.index for e in self.pkg.exports if e.class_index == 0]))
        if kind == 'object':
            return r.choice([mk(0x2A), mk(0x17), mk(0x17), mk(0x20, r.randrange(1, len(self.pkg.exports)))])
        return mk(0x0B)

    def expr(self, kind, d, lvalue=False):
        r = self.r
        have = self.vars.get(kind)
        x = r.random()
        if d <= 0 or x < 0.25:
            if have and (lvalue or r.random() < 0.7):
                return self.var(r.choice(have))
            return self.const(kind)
        if x < 0.55:
            base = self.expr(r.choice(['object', 'object', 'object', 'struct', 'class', 'interface']), d - 1, lvalue)
            e = self.member_of(base, kind, d)
            if e is not None:
                return e
        if not lvalue and x < 0.75 and kind in self.by_ret:
            idx, f = r.choice(self.by_ret[kind])
            args = self.args(self.w.func_params(f)[0], d)
            if f.name in ('AndAnd_BoolBool', 'OrOr_BoolBool'):
                args[1] = mk(0x18, None, args[1])
            return mk_native(idx, args)
        if x < 0.82 and kind in ('int', 'struct', 'object', 'bool'):
            idx = self.finish(self.expr('int', d - 1))
            return mk(0x57, 0, idx, self.expr('array', d - 1), sub=0) if r.random() < 0.8 else mk(
                0x1A, idx, self.expr(kind, d - 1))
        if lvalue:
            return self.var(r.choice(have)) if have else self.const(kind)
        if kind == 'int' and x < 0.86:
            return mk(0x57, self.expr('array', d - 1), sub=1)
        if x < 0.90:
            pick = [(c, v) for c, v in compiler.CAST_STD.items() if v[1] == kind]
            if pick:
                c, v = r.choice(pick)
                src = v[0] if v[0] in PRIMS or v[0] in ('object', 'interface') else 'struct'
                return mk(0x38, c, self.finish(self.expr(src, d - 1)))
            if kind == 'object':
                return mk(0x2E, r.choice([e.index for e in self.pkg.exports if e.class_index == 0]),
                          self.finish(self.expr('object', d - 1)))
        if x < 0.93:
            return mk(0x45, *[v for k in ('bool', kind, kind) for v in (self.finish(self.expr(k, d - 1)), None)][:5])
        return self.anything(d) if x < 0.97 else self.const(kind)

    def anything(self, d):
        """A random token with random operands of the right layout."""
        r = self.r
        tok = r.choice([t for t in TOKENS if t not in (0x4C, 0x15, 0x16, 0x57, 0x0C)] + [0x57] * 12)
        sub = r.choice(list(ARRAY_OPS)) if tok == 0x57 else None
        ops = []
        for c in ARRAY_OPS[sub][1] if tok == 0x57 else TOKENS[tok][1]:
            kinds = ['int', 'object', 'bool', 'string', 'array', 'struct', 'float']
            ops.append({
                'E': lambda: self.expr(r.choice(kinds), d - 1),
                'R': lambda: r.choice([0, r.randrange(1, len(self.pkg.exports)), -r.randrange(1, len(self.pkg.imports))]),
                'N': lambda: (r.randrange(len(self.pkg.names)), r.choice([0, 0, 2])),
                'B': lambda: r.randrange(256), 'W': lambda: r.randrange(65536),
                'S': lambda: None if r.random() < 0.9 else r.randrange(65536),
                'J': lambda: 0, 'I': lambda: r.randrange(-2**31, 2**31), 'Q': lambda: r.randrange(-2**63, 2**63),
                'F': lambda: self.const('float').ops[0][1], 'Z': lambda: 'zed', 'U': lambda: 'wide Ω',
                'P': lambda: [self.expr(r.choice(kinds), d - 1) for _ in range(r.randrange(3))],
                'T': lambda: None, 'V': lambda: None,
                'C': lambda: (0xFFFF, None) if r.random() < 0.3 else (0, self.expr('int', d - 1)),
            }[c]())
        return mk(tok, *ops, sub=sub)

    def stmt(self, d):
        r = self.r
        x = r.random()
        kinds = ['int', 'float', 'bool', 'string', 'object', 'struct', 'delegate', 'array', 'qword']
        if x < 0.35:
            k = r.choice(kinds)
            tok = {'bool': 0x14, 'delegate': 0x44}.get(k, 0x0F)
            return mk(tok, self.finish(self.expr(k, d, True), 'lvalue'), self.finish(self.expr(k, d)))
        if x < 0.45:
            return mk(0x07, 0, self.finish(self.expr('bool', d)))
        if x < 0.50:
            return mk(0x06, 0)
        if x < 0.56:
            ret = self.w.func_params(self.s.func)[1]
            if ret is not None and r.random() < 0.3:
                return mk(0x04, mk(0x3A, self.s.ref(ret)))
            return mk(0x04, mk(0x0B) if ret is None else self.finish(self.expr(self.s.prop_type(ret).kind, d)))
        if x < 0.60:
            return mk(0x47, None, self.finish(self.expr('int', d)), None)
        if x < 0.64:
            return mk(0x2F, self.finish(self.expr('object', d)), 0)
        if x < 0.68:
            return mk(r.choice([0x08, 0x30, 0x31]))
        if x < 0.72:
            return mk(r.choice([0x51, 0x52]), self.finish(self.expr('delegate', d)),
                      mk(0x49, (r.randrange(len(self.pkg.names)), 0)))
        if x < 0.75:
            return mk(0x0A, (0xFFFF, None) if r.random() < 0.3 else (0, self.expr('int', d)))
        if x < 0.90:
            idx, f = r.choice(list(self.w.natives.items()))
            fn = [o for o in self.s.members(self.s.cls).values() if o.cls == 'Function' and not self.w.struct(o).native]
            if r.random() < 0.7 and fn:
                f = r.choice(fn)
                a = self.args(self.w.func_params(f)[0], d)
                try:
                    if self.w.struct(f).func_flags & 1:
                        return mk(0x1C, self.s.ref(f), a)
                    return mk(r.choice([0x1B, 0x1B, 0x1B, 0x37]), self.p.name_tuple(f.name), a)
                except compiler.CompileError:
                    pass
            return mk_native(idx, self.args(self.w.func_params(f)[0], d) if self.w.struct(f).native else [])
        return self.anything(d)

    def script(self, n, d):
        stmts = [self.stmt(d) for _ in range(n)] + [mk(0x4C)]
        a = Assembler()
        starts = []
        for s in stmts:
            starts.append(a.m)
            a.node(s)
        # Point jumps at statements now that offsets are known.
        for s in stmts:
            todo = [s]
            while todo:
                x = todo.pop()
                todo += x.children()
                for i, (c, v) in enumerate(x.ops):
                    if c == 'J':
                        x.ops[i] = (c, self.r.choice(starts))
                    elif c == 'C' and v[0] != 0xFFFF:
                        x.ops[i] = (c, (self.r.choice(starts), v[1]))
        b = Assembler()
        for s in stmts:
            b.node(s)
        return bytes(b.out), b.m


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('out')
    ap.add_argument('--seed', type=int, default=1)
    ap.add_argument('--copies', type=int, default=2, help='extra classes in TAGame')
    ap.add_argument('--stmts', type=int, default=8, help='most statements per function')
    ap.add_argument('--depth', type=int, default=4)
    ap.add_argument('--fill', type=int, default=0, help='give code to at most N functions per package (0: all)')
    ap.add_argument('--bulk', type=int, default=0, help='MB of non-script data in TAGame')
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    rng = random.Random(a.seed)

    def write(scripts):
        for p in pkgs:
            p.write(os.path.join(a.out, p.name + '.upk'), scripts, random.Random(a.seed), 24 if p.name == 'Engine' else 36)

    pkgs = declare(a.copies, a.bulk)
    write({})
    w = World(a.out)
    ops = OperatorTable(w)
    scripts = {}
    for p in pkgs:
        todo = [i for i, e in enumerate(p.exports, 1) if e['cls'] in ('Function', 'State')]
        for i in todo[:a.fill or None]:
            compiler._force.clear()
            g = CodeGen(w, w._export_obj(w.pkgs[p.name], i), ops, rng)
            for _ in range(20):
                code, mem = g.script(rng.randrange(1, a.stmts + 1), rng.randrange(1, a.depth + 1))
                if mem < 0xF000:
                    break
            scripts[(p.name, i)] = code, mem
    write(scripts)
    print(f'{sum(len(p.exports) for p in pkgs)} exports, {len(scripts)} functions, '
          f'{sum(len(s) for s, _ in scripts.values())} bytes of code')


if __name__ == '__main__':
    main()
