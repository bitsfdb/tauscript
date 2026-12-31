import os
import struct
from upk import Package, Reader

SCRIPT_PACKAGES = ['Core', 'Engine', 'GFxUI', 'AkAudio', 'IpDrv', 'OnlineSubsystemEOS',
                   'OnlineSubsystemSteamworks', 'ProjectX', 'TAGame']

CPF_Parm = 0x80
CPF_OutParm = 0x100
CPF_ReturnParm = 0x400
CPF_OptionalParm = 0x10
CPF_Net = 0x20

FUNC_Final = 0x1
FUNC_Iterator = 0x4
FUNC_Latent = 0x8
FUNC_PreOperator = 0x10
FUNC_Net = 0x40
FUNC_Simulated = 0x100
FUNC_Exec = 0x200
FUNC_Native = 0x400
FUNC_Event = 0x800
FUNC_Operator = 0x1000
FUNC_Static = 0x2000
FUNC_Delegate = 0x100000

STRUCT_CLASSES = {'Class', 'ScriptStruct', 'State', 'Function'}

PRIMITIVES = {
    'ByteProperty': 'byte', 'IntProperty': 'int', 'BoolProperty': 'bool', 'FloatProperty': 'float',
    'StrProperty': 'string', 'NameProperty': 'name', 'QWordProperty': 'qword',
    'SQWordProperty': 'sqword', 'DelegateProperty': 'delegate', 'MapProperty': 'map',
}


class Obj:
    """A resolved object living in one package (export) - unified view."""
    __slots__ = ('pkg', 'index', 'name', 'cls', 'outer', 'path', 'info')

    def __repr__(self):
        return f'<{self.cls} {self.path}>'


class StructInfo:
    __slots__ = ('super', 'children', 'script_mem', 'script_disk', 'script_off',
                 'native', 'precedence', 'func_flags', 'friendly', 'hdr')


class PropInfo:
    __slots__ = ('array_dim', 'flags', 'category', 'extra', 'ref', 'ref2', 'kind')


def struct_header_offset(pkg, data, cls):
    if cls == 'Class':
        return 4
    return 12


def parse_struct(pkg, data, cls):
    s = StructInfo()
    o = struct_header_offset(pkg, data, cls)
    r = Reader(data, o)
    r.i32()
    s.super = r.i32()
    r.i32()
    s.children = r.i32()
    r.i32(); r.i32(); r.i32()
    s.script_mem = r.i32()
    s.script_disk = r.i32()
    s.script_off = r.p
    s.hdr = o
    s.native = s.precedence = s.func_flags = 0
    s.friendly = None
    if cls == 'Function':
        r.p = s.script_off + s.script_disk
        s.native = r.u16()
        s.precedence = r.u8()
        s.func_flags = r.u64()
        if s.func_flags & FUNC_Net:
            r.u16()
        s.friendly = pkg.read_name(r)
    return s


def parse_prop(pkg, data, cls):
    p = PropInfo()
    r = Reader(data, 12)
    r.i32()
    p.array_dim = r.i32()
    p.flags = r.u64()
    p.category = pkg.read_name(r)
    r.i32()
    if p.flags & CPF_Net:
        r.u16()
    p.extra = r.fstring()
    p.ref = p.ref2 = 0
    p.kind = PRIMITIVES.get(cls)
    if cls in ('ObjectProperty', 'ComponentProperty', 'InterfaceProperty', 'ClassProperty'):
        p.ref = r.i32()
        if cls == 'ClassProperty':
            r.i32(); r.i32()
            p.ref2 = r.i32()
        p.kind = {'InterfaceProperty': 'interface', 'ClassProperty': 'class'}.get(cls, 'object')
    elif cls in ('StructProperty', 'ArrayProperty', 'ByteProperty', 'DelegateProperty'):
        if r.p + 4 <= len(data):
            p.ref = r.i32()
        if cls == 'StructProperty':
            p.kind = 'struct'
        elif cls == 'ArrayProperty':
            p.kind = 'array'
    return p


class World:
    """All script packages of an installation, with cross-package object resolution."""

    def __init__(self, cooked_dir, names=SCRIPT_PACKAGES, verbose=False, replaced=None):
        self.dir = cooked_dir
        self.pkgs = {}
        self.by_path = {}
        self.objs = {}
        for n in names:
            f = (replaced or {}).get(n) or os.path.join(cooked_dir, n + '.upk')
            if not os.path.exists(f):
                continue
            if verbose:
                print('loading', n)
            pk = Package(f)
            pk.short = n
            self.pkgs[n] = pk
        for n, pk in self.pkgs.items():
            for e in pk.exports:
                o = self._export_obj(pk, e.index)
                self.by_path.setdefault(o.path.lower(), o)
        self.natives = {}
        for o in list(self.by_path.values()):
            if o.cls == 'Function':
                st = self.struct(o)
                if st and st.native:
                    self.natives.setdefault(st.native, o)

    def _export_obj(self, pk, idx):
        key = (pk.short, idx)
        o = self.objs.get(key)
        if o:
            return o
        o = Obj()
        o.pkg = pk
        o.index = idx
        e = pk.exports[idx - 1]
        o.name = e.name
        o.cls = pk.obj_class(idx)
        o.outer = e.outer
        p = pk.obj_path(idx)
        o.path = p if e.outer else p
        o.info = None
        self.objs[key] = o
        return o

    def resolve(self, pk, ref):
        """Package-local ref -> Obj (following imports into other loaded packages)."""
        if ref == 0:
            return None
        if ref > 0:
            return self._export_obj(pk, ref)
        im = pk.imports[-ref - 1]
        path = pk.obj_path(ref)
        o = self.by_path.get(path.lower())
        if o is None:
            parts = path.split('.', 1)
            if len(parts) == 2 and parts[0] in self.pkgs:
                o = self.by_path.get(parts[1].lower())
        if o is None:
            o = Obj()
            o.pkg = pk
            o.index = ref
            o.name = im.name
            o.cls = im.class_name
            o.outer = im.outer
            o.path = path
            o.info = None
        return o

    def struct(self, o):
        if o is None or o.index <= 0 or o.cls not in STRUCT_CLASSES:
            return None
        if o.info is None:
            d = o.pkg.export_data(o.pkg.exports[o.index - 1])
            if len(d) < 48:
                return None
            o.info = parse_struct(o.pkg, d, o.cls)
        return o.info

    def prop(self, o):
        if o is None or o.index <= 0 or not o.cls.endswith('Property'):
            return None
        if o.info is None:
            d = o.pkg.export_data(o.pkg.exports[o.index - 1])
            o.info = parse_prop(o.pkg, d, o.cls)
        return o.info

    def children(self, o):
        st = self.struct(o)
        out = []
        if not st:
            return out
        c = st.children
        guard = 0
        while c and guard < 100000:
            co = self.resolve(o.pkg, c)
            if co is None or co.index <= 0:
                break
            out.append(co)
            d = co.pkg.export_data(co.pkg.exports[co.index - 1])
            nxt_off = 4 if co.cls == 'Class' else 12
            if len(d) < nxt_off + 4:
                break
            c = struct.unpack_from('<i', d, nxt_off)[0]
            guard += 1
        return out

    def super_of(self, o):
        if o is None or o.index <= 0:
            return None
        e = o.pkg.exports[o.index - 1]
        return self.resolve(o.pkg, e.super_index) if e.super_index else None

    def script(self, o):
        st = self.struct(o)
        if not st:
            return b''
        d = o.pkg.export_data(o.pkg.exports[o.index - 1])
        return d[st.script_off:st.script_off + st.script_disk]

    def find(self, path):
        return self.by_path.get(path.lower())

    def func_params(self, f):
        params, ret = [], None
        for c in self.children(f):
            pi = self.prop(c)
            if not pi or not (pi.flags & CPF_Parm):
                continue
            if pi.flags & CPF_ReturnParm:
                ret = c
            else:
                params.append(c)
        return params, ret

    def type_name(self, p):
        pi = self.prop(p)
        if pi is None:
            return p.cls.replace('Property', '').lower() if p else '?'
        k = pi.kind
        if k == 'object':
            return self.resolve(p.pkg, pi.ref).name if pi.ref else 'Object'
        if k == 'interface':
            return self.resolve(p.pkg, pi.ref).name if pi.ref else 'Interface'
        if k == 'class':
            return f'class<{self.resolve(p.pkg, pi.ref2).name}>' if pi.ref2 else 'class'
        if k == 'struct':
            return self.resolve(p.pkg, pi.ref).name if pi.ref else 'struct'
        if k == 'array':
            inner = self.resolve(p.pkg, pi.ref)
            return f'array<{self.type_name(inner)}>' if inner else 'array'
        if k == 'byte' and pi.ref:
            return self.resolve(p.pkg, pi.ref).name
        if k == 'delegate':
            fn = self.resolve(p.pkg, pi.ref)
            return f'delegate<{fn.name}>' if fn else 'delegate'
        return k or p.cls
