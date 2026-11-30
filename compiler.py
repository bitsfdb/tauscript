import struct
from bytecode import Node, encode
from opcodes import TOKENS, ARRAY_OPS, END_OF_SCRIPT
from lexer import tokenize, SyntaxErr
from model import (CPF_OutParm, CPF_ReturnParm, CPF_Parm, CPF_OptionalParm, FUNC_Final, FUNC_Native,
                   FUNC_Operator, FUNC_PreOperator, FUNC_Static)

TOKEN_BY_NAME = {v[0].lower(): k for k, v in TOKENS.items()}
ARRAY_OP_BY_NAME = {v[0].lower(): k for k, v in ARRAY_OPS.items()}

ACCESS_HEADS = {0x19, 0x12, 0x35, 0x1A, 0x2D}
CONTAINER_SLOT = {0x19: 1, 0x12: 1, 0x35: 4, 0x1A: 1, 0x2D: 0}

BINARY_PREC = {
    '**': 12, '*': 16, '/': 16, '%': 18, '+': 20, '-': 20, '<<': 22, '>>': 22, '>>>': 22,
    '<': 24, '>': 24, '<=': 24, '>=': 24, '==': 24, '~=': 24, '!=': 26,
    '&': 28, '^': 28, '|': 28, '&&': 30, '^^': 30, '||': 32,
    '*=': 34, '/=': 34, '+=': 34, '-=': 34, '$': 40, '@': 40, '$=': 44, '@=': 44, '-=': 45,
}
ASSIGN_PREC = 100

CAST_STD = {
    0x39: ('rotator', 'vector'), 0x3A: ('byte', 'int'), 0x3B: ('byte', 'bool'), 0x3C: ('byte', 'float'),
    0x3D: ('int', 'byte'), 0x3E: ('int', 'bool'), 0x3F: ('int', 'float'), 0x40: ('bool', 'byte'),
    0x41: ('bool', 'int'), 0x42: ('bool', 'float'), 0x43: ('float', 'byte'), 0x44: ('float', 'int'),
    0x45: ('float', 'bool'), 0x47: ('object', 'bool'), 0x48: ('name', 'bool'), 0x49: ('string', 'byte'),
    0x4A: ('string', 'int'), 0x4B: ('string', 'bool'), 0x4C: ('string', 'float'), 0x4D: ('string', 'vector'),
    0x4E: ('string', 'rotator'), 0x4F: ('vector', 'bool'), 0x50: ('vector', 'rotator'), 0x51: ('rotator', 'bool'),
    0x52: ('byte', 'string'), 0x53: ('int', 'string'), 0x54: ('bool', 'string'), 0x55: ('float', 'string'),
    0x56: ('object', 'string'), 0x57: ('name', 'string'), 0x58: ('vector', 'string'), 0x59: ('rotator', 'string'),
    0x5A: ('delegate', 'string'), 0x60: ('string', 'name'),
}
CAST_STD.update({
    0x36: ('interface', 'object'), 0x61: ('qword', 'int'), 0x62: ('int', 'qword'), 0x63: ('qword', 'string'),
    0x64: ('string', 'qword'), 0x65: ('struct', 'string'), 0x67: ('uniquenetid', 'string'),
    0x68: ('qword', 'float'), 0x69: ('float', 'qword'), 0x71: ('sqword', 'int'), 0x72: ('int', 'sqword'),
    0x73: ('sqword', 'string'), 0x75: ('sqword', 'float'), 0x78: ('sqword', 'qword'),
})
CAST_TABLE = {v: k for k, v in CAST_STD.items()}
CAST_TABLE[('array', 'string')] = 0x65
CAST_DST = {v[1] for v in CAST_STD.values()} | {'qword', 'sqword', 'object'}


class CompileError(Exception):
    pass


class NeedImport(CompileError):
    def __init__(self, obj):
        super().__init__(f'object {obj.path} is not imported by this package')
        self.obj = obj


def mk(tok, *ops, sub=None):
    n = Node(tok)
    n.sub = sub
    lay = ARRAY_OPS[sub][1] if tok == 0x57 else TOKENS[tok][1]
    if len(lay) != len(ops):
        raise CompileError(f'{TOKENS[tok][0]} expects {len(lay)} operands, got {len(ops)}')
    n.ops = list(zip(lay, ops))
    return n


def mk_native(idx, args):
    n = Node(idx if idx < 0x100 else 0x70 | (idx >> 8))
    n.native = idx
    n.ops = [('P', list(args))]
    return n


class Type:
    __slots__ = ('kind', 'obj', 'inner')

    def __init__(self, kind, obj=None, inner=None):
        self.kind, self.obj, self.inner = kind, obj, inner

    def __eq__(self, o):
        return isinstance(o, Type) and self.kind == o.kind and (self.obj is o.obj or self.obj is None or o.obj is None)

    def __hash__(self):
        return hash(self.kind)

    def __repr__(self):
        return f'{self.kind}' + (f'<{self.obj.name}>' if self.obj is not None else '')


UNKNOWN = Type('unknown')
VOID = Type('void')


class Scope:
    def __init__(self, world, func):
        self.w = world
        self.func = func
        self.pkg = func.pkg
        self.fst = world.struct(func)
        self.state = None
        self.cls = None
        o = world.resolve(self.pkg, func.outer) if func.cls != 'Class' else func
        while o is not None:
            if o.cls == 'State' and self.state is None and o is not func:
                self.state = o
            if o.cls == 'Class':
                self.cls = o
                break
            o = world.resolve(o.pkg, o.outer)
        self.locals = {}
        if func.cls in ('Function', 'State'):
            for c in world.children(func):
                if c.cls.endswith('Property'):
                    self.locals.setdefault(c.name.lower(), c)
        self.is_native_func = bool(self.fst and self.fst.func_flags & FUNC_Native)
        self.allow_add = False
        self._paths = None
        self._imp = None
        self._exp = None
        self._member_cache = {}

    def ref(self, obj):
        if obj is None:
            return 0
        if obj.pkg is self.pkg and obj.index > 0:
            return obj.index
        if obj.pkg is self.pkg and obj.index < 0:
            return obj.index
        self.ref_from_path_imports()
        r = self._imp.get(obj.path.lower())
        if r is None and obj.pkg is not self.pkg:
            r = self._imp.get((obj.pkg.short + '.' + obj.path).lower())
        if r is None:
            if not self.allow_add:
                raise NeedImport(obj)
            r = self.add_import_chain(obj)
        return r

    def path_map(self):
        if self._paths is None:
            m = {}
            pk = self.pkg
            for e in pk.exports:
                m.setdefault(pk.obj_path(e.index).lower(), e.index)
            for i in range(len(pk.imports)):
                m.setdefault(pk.obj_path(-(i + 1)).lower(), -(i + 1))
            self._paths = m
        return self._paths

    def class_package(self, cls_name):
        c = self.w.find(cls_name)
        return c.pkg.short if c is not None and c.cls == 'Class' else 'Core'

    def add_import_chain(self, obj):
        chain = []
        o = obj
        while o is not None:
            chain.append(o)
            o = self.w.resolve(o.pkg, o.outer) if o.outer else None
        chain.reverse()
        pm = self.path_map()
        pkname = obj.pkg.short
        outer = pm.get(pkname.lower())
        if outer is None:
            outer = self.pkg.add_import('Core', 'Package', 0, pkname)
            pm[pkname.lower()] = outer
        path = pkname
        for o in chain:
            path = path + '.' + o.name
            r = pm.get(path.lower())
            if r is None:
                r = self.pkg.add_import(self.class_package(o.cls), o.cls, outer, o.name)
                pm[path.lower()] = r
            outer = r
        self._imp = None
        return outer

    def obj(self, ref):
        return self.w.resolve(self.pkg, ref)

    def by_path(self, path):
        if path.startswith('#'):
            return self.obj(int(path[1:]))
        if self._exp is None:
            self._exp = {}
            for e in self.pkg.exports:
                self._exp.setdefault(self.pkg.obj_path(e.index).lower(), e.index)
        r = self._exp.get(path.lower())
        if r is not None:
            return self.obj(r)
        self.ref_from_path_imports()
        r = self._imp.get(path.lower())
        if r is not None:
            return self.obj(r)
        o = self.w.find(path)
        if o is None and '.' in path and path.split('.', 1)[0] in self.w.pkgs:
            o = self.w.find(path.split('.', 1)[1])
        if o is None:
            raise CompileError(f'unknown object path {path}')
        return o

    def ref_from_path_imports(self):
        if self._imp is None:
            self._imp = {}
            for i in range(len(self.pkg.imports)):
                p = self.pkg.obj_path(-(i + 1)).lower()
                self._imp.setdefault(p, -(i + 1))
                if '.' in p:
                    self._imp.setdefault(p.split('.', 1)[1], -(i + 1))

    def path_of(self, ref):
        o = self.obj(ref)
        if o is None:
            return 'None'
        if ref > 0:
            return self.pkg.obj_path(ref)
        return self.pkg.obj_path(ref)

    def members(self, container):
        """name(lower) -> Obj for a class / struct / state, walking supers."""
        if container is None:
            return {}
        key = id(container)
        m = self._member_cache.get(key)
        if m is not None:
            return m
        m = {}
        o = container
        guard = 0
        while o is not None and guard < 64:
            for c in self.w.children(o):
                m.setdefault(c.name.lower(), c)
            o = self.w.super_of(o)
            guard += 1
        self._member_cache[key] = m
        return m

    def lookup(self, name):
        n = name.lower()
        if n in self.locals:
            return self.locals[n]
        if self.state is not None:
            st = self.members(self.state)
            if n in st:
                return st[n]
        return self.members(self.cls).get(n)

    def prop_type(self, p):
        if p is None:
            return UNKNOWN
        pi = self.w.prop(p)
        if pi is None:
            return UNKNOWN
        k = pi.kind
        if k in ('object', 'interface'):
            return Type(k, self.w.resolve(p.pkg, pi.ref) if pi.ref else None)
        if k == 'class':
            return Type('class', self.w.resolve(p.pkg, pi.ref2) if pi.ref2 else None)
        if k == 'struct':
            return Type('struct', self.w.resolve(p.pkg, pi.ref) if pi.ref else None)
        if k == 'array':
            inner = self.w.resolve(p.pkg, pi.ref) if pi.ref else None
            return Type('array', inner, self.prop_type(inner) if inner is not None else UNKNOWN)
        if k == 'byte':
            return Type('byte', self.w.resolve(p.pkg, pi.ref) if pi.ref else None)
        return Type(k or 'unknown')

    def func_ret_type(self, f):
        if f is None:
            return UNKNOWN
        _, ret = self.w.func_params(f)
        return self.prop_type(ret) if ret is not None else VOID

    def struct_named(self, name):
        o = self.w.find('Object.' + name)
        return o


def is_bool_prop(scope, p):
    return p is not None and p.cls == 'BoolProperty'


class Typer:
    def __init__(self, scope):
        self.s = scope

    def of(self, n):
        s = self.s
        if n.native is not None:
            f = s.w.natives.get(n.native)
            return s.func_ret_type(f)
        t = n.tok
        if t in (0x01, 0x02, 0x03, 0x29, 0x2B, 0x46):
            return s.prop_type(s.obj(n.ops[0][1]))
        if t in (0x2D, 0x5E, 0x4A):
            return self.of(n.ops[0][1]) if t != 0x2D else Type('bool')
        if t in (0x19, 0x12):
            return self.of(n.ops[5][1])
        if t == 0x35:
            return s.prop_type(s.obj(n.ops[0][1]))
        if t in (0x1D, 0x25, 0x26, 0x2C, 0x55):
            return Type('int')
        if t == 0x24:
            return Type('byte')
        if t == 0x1E:
            return Type('float')
        if t in (0x1F, 0x34, 0x5C):
            return Type('string')
        if t == 0x21:
            return Type('name')
        if t in (0x27, 0x28, 0x32, 0x33, 0x3B, 0x3C, 0x3D, 0x3E):
            return Type('bool')
        if t == 0x59:
            return Type('qword')
        if t == 0x60:
            return Type('sqword')
        if t == 0x23:
            return Type('struct', s.w.find('Object.Vector'))
        if t == 0x22:
            return Type('struct', s.w.find('Object.Rotator'))
        if t == 0x17:
            return Type('object', s.cls)
        if t == 0x2A:
            return Type('object', None)
        if t == 0x20:
            o = s.obj(n.ops[0][1])
            if o is not None and o.cls == 'Class':
                return Type('class', o)
            return Type('object', s.w.find(o.cls) if o is not None else None)
        if t in (0x2E, 0x4B):
            return Type('object' if t == 0x2E else 'interface', s.obj(n.ops[0][1]))
        if t == 0x13:
            return Type('class', s.obj(n.ops[0][1]))
        if t == 0x1C:
            return s.func_ret_type(s.obj(n.ops[0][1]))
        if t in (0x1B, 0x37):
            f = s.lookup(s.pkg.fname(*n.ops[0][1]))
            return s.func_ret_type(f) if f is not None and f.cls == 'Function' else UNKNOWN
        if t == 0x1A:
            return self.of(n.ops[1][1]) if False else s.prop_type(self._base_prop(n.ops[1][1]))
        if t == 0x57:
            if n.sub == 0x00:
                at = self.of(n.ops[2][1])
                return at.inner if at.kind == 'array' and at.inner else UNKNOWN
            if n.sub == 0x01:
                return Type('int')
            return UNKNOWN
        if t == 0x45:
            return self.of(n.ops[2][1])
        if t == 0x38:
            dst = CAST_STD.get(n.ops[0][1], (None, None))[1]
            if dst in ('vector', 'rotator'):
                return Type('struct', s.w.find('Object.' + dst.capitalize()))
            return Type(dst) if dst else UNKNOWN
        if t in (0x49, 0x43):
            return Type('delegate')
        if t == 0x11:
            c = n.ops[3][1]
            if c.tok == 0x20:
                return Type('object', s.obj(c.ops[0][1]))
            return Type('object', None)
        if t == 0x56:
            return self.of(n.ops[1][1])
        if t == 0x58:
            return self.of(n.ops[0][1])
        return UNKNOWN

    def _base_prop(self, n):
        while n.tok in (0x5E, 0x2D) and n.native is None:
            n = n.ops[0][1]
        if n.native is None and n.tok in (0x01, 0x02, 0x03, 0x2B, 0x46, 0x29):
            return self.s.obj(n.ops[0][1])
        if n.native is None and n.tok in (0x19, 0x12):
            return self._base_prop(n.ops[5][1])
        if n.native is None and n.tok == 0x35:
            return self.s.obj(n.ops[0][1])
        return None


def type_matches(arg, param):
    if param.kind == 'unknown' or arg.kind == 'unknown':
        return False
    if param.kind != arg.kind:
        if param.kind == 'object' and arg.kind in ('object', 'class'):
            return True
        return False
    if param.kind in ('struct',) and param.obj is not None and arg.obj is not None:
        return param.obj.name.lower() == arg.obj.name.lower()
    return True


class OperatorTable:
    def __init__(self, world):
        self.w = world
        self.by_symbol = {}
        for idx, f in world.natives.items():
            st = world.struct(f)
            if not (st.func_flags & FUNC_Operator):
                continue
            sym = st.friendly
            self.by_symbol.setdefault(sym, []).append((idx, f, st))

    def candidates(self, sym, arity, pre=None):
        out = []
        for idx, f, st in self.by_symbol.get(sym, []):
            params, _ = self.w.func_params(f)
            if len(params) != arity:
                continue
            if arity == 1 and pre is not None and bool(st.func_flags & FUNC_PreOperator) != pre:
                continue
            out.append((idx, f, params))
        return out


class Parser:
    def __init__(self, scope, src, optable):
        CLOSURE_SCOPE[0] = scope
        self.s = scope
        self.w = scope.w
        self.toks = tokenize(src)
        self.i = 0
        self.typer = Typer(scope)
        self.ops = optable

    def peek(self, k=0):
        return self.toks[self.i + k]

    def next(self):
        t = self.toks[self.i]
        self.i += 1
        return t

    def at(self, kind, val=None, k=0):
        t = self.toks[self.i + k]
        return t.kind == kind and (val is None or t.val == val)

    def at_op(self, val, k=0):
        return self.at('op', val, k)

    def at_kw(self, val, k=0):
        t = self.toks[self.i + k]
        return t.kind == 'id' and t.val.lower() == val

    def expect_op(self, val):
        t = self.next()
        if t.kind != 'op' or t.val != val:
            raise SyntaxErr(f'expected {val!r} at {t.pos}, got {t.val!r}')
        return t

    def expect_id(self):
        t = self.next()
        if t.kind != 'id':
            raise SyntaxErr(f'expected identifier at {t.pos}, got {t.val!r}')
        return t.val

    def err(self, msg):
        t = self.peek()
        return CompileError(f'{msg} (at offset {t.pos}, near {t.val!r})')

    # ---------------- statements ----------------
    def parse_body(self):
        stmts = []
        labels = {}
        while not self.at('eof') and not self.at_op('}'):
            if self.at('id') and self.at_op(':', 1) and not self.at_op('::', 1):
                lab = self.next().val
                self.next()
                labels[lab] = len(stmts)
                continue
            stmts.append(self.statement())
        return stmts, labels

    def statement(self):
        if self.at_kw('goto') and self.at('id', None, 1):
            self.next()
            lab = self.next().val
            self.expect_op(';')
            return mk(0x06, ('label', lab))
        if self.at_kw('ifnot'):
            self.next()
            self.expect_op('(')
            cond = self.expr_value()
            self.expect_op(')')
            if not self.at_kw('goto'):
                raise self.err('expected goto after ifnot (...)')
            self.next()
            lab = self.next().val
            self.expect_op(';')
            return mk(0x07, ('label', lab), cond)
        if self.at_kw('return'):
            self.next()
            if self.at_op(';'):
                self.next()
                return mk(0x04, mk(0x0B))
            if self.at_kw('implicit'):
                self.next()
                self.expect_op(';')
                _, ret = self.w.func_params(self.s.func)
                return mk(0x04, mk(0x3A, self.s.ref(ret)))
            e = self.expr_value()
            self.expect_op(';')
            return mk(0x04, e)
        if self.at_kw('stop') and self.at_op(';', 1):
            self.next(); self.next()
            return mk(0x08)
        if self.at_kw('iternext') and self.at_op(';', 1):
            self.next(); self.next()
            return mk(0x31)
        if self.at_kw('iterpop') and self.at_op(';', 1):
            self.next(); self.next()
            return mk(0x30)
        if self.at_kw('case'):
            self.next()
            if self.at_kw('default'):
                self.next()
                self.expect_op(';')
                return mk(0x0A, (0xFFFF, None))
            self.expect_op('(')
            e = self.finish(self.expression('value'), 'literal')
            self.expect_op(')')
            if not self.at_kw('next'):
                raise self.err('expected next')
            self.next()
            lab = self.next().val
            self.expect_op(';')
            return mk(0x0A, (('label', lab), e))
        if self.at_kw('defaultparm'):
            self.next()
            self.expect_op('(')
            e = self.expr_value()
            self.expect_op(')')
            self.expect_op(';')
            return mk(0x47, None, e, None)
        if self.at_kw('foreach'):
            self.next()
            e = self.expr_value()
            if not self.at_kw('until'):
                raise self.err('expected until')
            self.next()
            lab = self.next().val
            self.expect_op(';')
            return mk(0x2F, e, ('label', lab))
        e = self.expression(slot='stmt')
        self.expect_op(';')
        return e

    # ---------------- expressions ----------------
    def expr_value(self):
        return self.finish(self.expression(slot='value'), 'value')

    def expression(self, slot='value'):
        lhs = self.binary(0)
        if self.at_op('?'):
            self.next()
            a = self.expression('value')
            self.expect_op(':')
            b = self.expression('value')
            lhs = mk(0x45, self.finish(lhs, 'value'), None, self.finish(a, 'value'), None, self.finish(b, 'value'))
        if self.at_op('='):
            self.next()
            rhs = self.expression('value')
            return self.make_assign(lhs, rhs)
        return lhs

    def make_assign(self, lhs, rhs):
        lt = self.typer.of(lhs)
        lhs = self.finish(lhs, 'lvalue')
        rhs = self.finish(rhs, 'value')
        if lt.kind == 'bool':
            return mk(0x14, lhs, rhs)
        if lt.kind == 'delegate':
            return mk(0x44, lhs, rhs)
        return mk(0x0F, lhs, rhs)

    def binary(self, min_prec):
        lhs = self.unary()
        while True:
            t = self.peek()
            if t.kind != 'op' or t.val not in BINARY_PREC:
                break
            prec = BINARY_PREC[t.val]
            if prec < min_prec:
                break
            sym = t.val
            self.next()
            rhs = self.binary(prec + 1)
            lhs = self.make_binop(sym, lhs, rhs)
        return lhs

    def make_binop(self, sym, a, b):
        ta, tb = self.typer.of(a), self.typer.of(b)
        if sym in ('+=', '-=') and ta.kind == 'delegate':
            if b.native is None and b.tok == 0x43 and b.ops[1][1] == 0:
                b = mk(0x49, b.ops[0][1])
            return mk(0x52 if sym == '+=' else 0x51, self.finish(a, 'value'), self.finish(b, 'value'))
        cands = self.ops.candidates(sym, 2)
        best = []
        for idx, f, params in cands:
            pa, pb = self.s.prop_type(params[0]), self.s.prop_type(params[1])
            if type_matches(ta, pa) and type_matches(tb, pb):
                best.append((idx, f, params))
        if len(best) > 1:
            exact = [c for c in best if self.s.prop_type(c[2][0]).kind == ta.kind and self.s.prop_type(c[2][1]).kind == tb.kind]
            if exact:
                best = exact
        if len(best) != 1:
            raise CompileError(f'cannot resolve operator {sym} for ({ta}, {tb}); {len(best)} candidates')
        idx, f, params = best[0]
        return self.make_native_call(idx, f, [a, b])

    def make_native_call(self, idx, f, args):
        params, _ = self.w.func_params(f)
        args = self.finish_args(args, params)
        n = mk_native(idx, args)
        st = self.w.struct(f)
        if f.name in ('AndAnd_BoolBool', 'OrOr_BoolBool') and len(args) == 2 and not (args[1].native is None and args[1].tok == 0x18):
            n.ops[0][1][1] = mk(0x18, None, args[1])
        return n

    def finish_args(self, args, params):
        out = []
        for i, a in enumerate(args):
            p = params[i] if i < len(params) else None
            pi = self.w.prop(p) if p is not None else None
            slot = 'lvalue' if (pi is not None and pi.flags & CPF_OutParm) else 'value'
            out.append(self.finish(a, slot))
        return out

    def unary(self):
        t = self.peek()
        if t.kind == 'op' and t.val in ('!', '-', '~', '++', '--'):
            self.next()
            operand = self.unary()
            return self.make_unop(t.val, operand, pre=True)
        e = self.postfix(self.primary())
        while self.at_op('++') or self.at_op('--'):
            sym = self.next().val
            e = self.make_unop(sym, e, pre=False)
        return e

    def make_unop(self, sym, a, pre):
        ta = self.typer.of(a)
        best = []
        for idx, f, params in self.ops.candidates(sym, 1, pre=pre):
            if type_matches(ta, self.s.prop_type(params[0])):
                best.append((idx, f, params))
        if len(best) > 1:
            exact = [c for c in best if self.s.prop_type(c[2][0]).kind == ta.kind]
            if exact:
                best = exact
        if len(best) != 1:
            raise CompileError(f'cannot resolve unary operator {sym} for {ta}')
        idx, f, params = best[0]
        return self.make_native_call(idx, f, [a])

    def args(self):
        self.expect_op('(')
        out = []
        if self.at_op(')'):
            self.next()
            return out
        while True:
            if self.at('id', '_') and (self.at_op(',', 1) or self.at_op(')', 1)):
                self.next()
                out.append(mk(0x48))
            else:
                out.append(self.expression('value'))
            if self.at_op(','):
                self.next()
                continue
            self.expect_op(')')
            return out

    def pad_args(self, args, params):
        while len(args) < len(params):
            args.append(mk(0x48))
        return args

    def objref_path(self):
        parts = [self.expect_id()]
        while self.at_op('.') and self.at('id', None, 1):
            self.next()
            parts.append(self.next().val)
        return '.'.join(parts)

    def at_ref(self):
        self.expect_op('@')
        if self.at_op('#'):
            self.next()
            t = self.next()
            return t.val
        if self.at('id', 'None'):
            self.next()
            return 0
        if self.at('name'):
            path = self.next().val
        else:
            path = self.objref_path()
        return self.s.ref(self.s.by_path(path))

    def name_lit(self):
        t = self.next()
        if t.kind != 'name':
            raise self.err('expected name literal')
        num = 0
        if self.at_op('#'):
            self.next()
            num = self.next().val
        idx = self.s.pkg.find_name(t.val)
        if idx is None:
            if not self.s.allow_add:
                raise CompileError(f'name {t.val!r} is not in the package name table')
            idx = self.s.pkg.add_name(t.val)
        return (idx, num)

    def primary(self):
        t = self.peek()
        if t.kind == 'int':
            self.next()
            v = t.val
            if t.suffix == 'b':
                return mk(0x24, v & 0xFF)
            if t.suffix == 'i':
                return mk(0x1D, v)
            if t.suffix == 'q':
                return mk(0x59, v)
            if t.suffix == 's':
                return mk(0x60, v)
            if t.suffix == 'f':
                return mk(0x1E, float(v))
            if v == 0:
                return mk(0x25)
            if v == 1:
                return mk(0x26)
            if 0 <= v <= 255:
                return mk(0x2C, v)
            return mk(0x1D, v)
        if t.kind == 'float':
            self.next()
            return mk(0x1E, t.val)
        if t.kind == 'str':
            self.next()
            return mk(0x1F, t.val)
        if t.kind == 'ustr':
            self.next()
            return mk(0x34, t.val)
        if t.kind == 'name':
            return mk(0x21, self.name_lit())
        if t.kind == 'op' and t.val == '(':
            self.next()
            e = self.expression('value')
            self.expect_op(')')
            return e
        if t.kind == 'op' and t.val == '#':
            return self.universal()
        if t.kind == 'op' and t.val == '@':
            ref = self.at_ref()
            f = self.s.obj(ref)
            if self.at_op('('):
                a = self.args()
                params, _ = self.w.func_params(f) if f is not None and f.cls == 'Function' else ([], None)
                return mk(0x1C, ref, self.finish_args(a, params))
            return mk(0x20, ref)
        if t.kind != 'id':
            raise self.err('unexpected token')
        name = t.val
        low = name.lower()
        if self.at('name', None, 1):
            self.next()
            path = self.next().val
            return mk(0x20, self.s.ref(self.s.by_path(path)))
        if low == 'true':
            self.next(); return mk(0x27)
        if low == 'false':
            self.next(); return mk(0x28)
        if low == 'none':
            self.next(); return mk(0x2A)
        if low == 'self':
            self.next(); return mk(0x17)
        if low == 'nothing':
            self.next(); return mk(0x0B)
        if low == 'emptydelegate':
            self.next(); return mk(0x3F)
        if low == 'vect' and self.at_op('(', 1):
            self.next()
            a = self._const_list(3, float)
            return mk(0x23, *a)
        if low == 'rot' and self.at_op('(', 1):
            self.next()
            a = self._const_list(3, int)
            return mk(0x22, *a)
        if low == 'asfloat' and self.at_op('(', 1):
            self.next()
            v = self._const_list(1, int)[0]
            return mk(0x1E, struct.unpack('<f', struct.pack('<I', v & 0xFFFFFFFF))[0])
        if low in ('rv', 'raw') and self.at_op('(', 1):
            self.next()
            self.expect_op('(')
            e = self.expression('value')
            self.expect_op(')')
            setattr_force(e, 'rv' if low == 'rv' else 'raw')
            return e
        if low == 'default' and self.at_op('.', 1):
            self.next(); self.next()
            nm = self.expect_id()
            p = self.s.lookup(nm)
            if p is None:
                raise self.err(f'unknown default property {nm}')
            return self.var_node(0x02, p)
        if low == 'global' and self.at_op('.', 1):
            self.next(); self.next()
            nm = self.expect_id()
            a = self.args()
            return mk(0x37, self.name_tuple(nm), self.finish_args(a, []))
        if low == 'virtual' and self.at('id', None, 1):
            self.next()
            nm = self.expect_id()
            a = self.args()
            f = self.s.lookup(nm)
            params = self.w.func_params(f)[0] if f is not None and f.cls == 'Function' else []
            return mk(0x1B, self.name_tuple(nm), self.finish_args(a, params))
        if low == 'class' and self.at_op('<', 1):
            pass
        self.next()
        if self.at_op('('):
            return self.call_by_name(name, None)
        return self.ident(name)

    def name_tuple(self, nm):
        idx = self.s.pkg.find_name(nm)
        if idx is None:
            if not self.s.allow_add:
                raise CompileError(f'name {nm!r} not in package name table')
            idx = self.s.pkg.add_name(nm)
        return (idx, 0)

    def _const_list(self, n, conv):
        self.expect_op('(')
        out = []
        for i in range(n):
            t = self.next()
            if t.kind not in ('int', 'float'):
                raise self.err('expected number')
            out.append(conv(t.val))
            if i < n - 1:
                self.expect_op(',')
        self.expect_op(')')
        return out

    def var_node(self, tok, p):
        n = mk(tok, self.s.ref(p))
        if is_bool_prop(self.s, p) and tok != 0x29:
            n = mk(0x2D, n)
        return n

    def ident(self, name):
        p = self.s.lookup(name)
        if p is None:
            raise CompileError(f'unknown identifier {name}')
        if p.cls.endswith('Property'):
            pi = self.w.prop(p)
            local = p.name.lower() in self.s.locals and self.s.locals[p.name.lower()] is p
            if local:
                if self.s.is_native_func and pi.flags & CPF_Parm:
                    tok = 0x29
                elif pi.flags & CPF_OutParm and pi.flags & CPF_Parm and not pi.flags & CPF_ReturnParm:
                    tok = 0x46
                else:
                    tok = 0x2B
            else:
                tok = 0x01
            return self.var_node(tok, p)
        if p.cls == 'Function':
            return mk(0x43, self.name_tuple(p.name), 0)
        if p.cls == 'Const':
            raise CompileError(f'const {name} needs an explicit value')
        raise CompileError(f'{name} is a {p.cls}, not a variable')

    def call_by_name(self, name, ctx_type):
        a = self.args()
        if ctx_type is None:
            f = self.s.lookup(name)
            if (f is None or f.cls not in ('Function',) and not f.cls.endswith('Property')) and len(a) == 1:
                low = name.lower()
                if low in CAST_DST:
                    src = self.typer.of(a[0]).kind
                    if src == 'class' or (src == 'interface' and low != 'object'):
                        src = 'object'
                    if src == 'struct':
                        st = self.typer.of(a[0]).obj
                        src = st.name.lower() if st is not None else 'struct'
                    code = CAST_TABLE.get((src, low))
                    if code is None and self.typer.of(a[0]).kind == 'struct':
                        code = CAST_TABLE.get(('struct', low))
                    if code is None:
                        raise CompileError(f'no cast {src} -> {low}')
                    return mk(0x38, code, self.finish(a[0], 'value'))
                co = f if f is not None and f.cls == 'Class' else self.w.find(name)
                if co is not None and co.cls == 'Class':
                    return mk(0x2E, self.s.ref(co), self.finish(a[0], 'value'))
        else:
            f = self.s.members(ctx_type.obj).get(name.lower()) if ctx_type.obj is not None else None
        if f is None:
            fo = self.w.find('Object.' + name)
            if fo is not None and fo.cls == 'Function':
                f = fo
        if f is not None and f.cls == 'DelegateProperty':
            pi = self.w.prop(f)
            fn = self.w.resolve(f.pkg, pi.ref) if pi.ref else None
            params = self.w.func_params(fn)[0] if fn is not None else []
            return mk(0x42, 0, self.s.ref(f), self.name_tuple(fn.name if fn is not None else name), self.finish_args(a, params))
        if f is None or f.cls != 'Function':
            return mk(0x1B, self.name_tuple(name), self.finish_args(a, []))
        st = self.w.struct(f)
        params, _ = self.w.func_params(f)
        if st.native and st.func_flags & FUNC_Final:
            return self.make_native_call(st.native, f, a)
        if st.func_flags & FUNC_Final:
            return mk(0x1C, self.s.ref(f), self.finish_args(a, params))
        return mk(0x1B, self.name_tuple(f.name), self.finish_args(a, params))

    def postfix(self, e):
        while True:
            if self.at_op('.') or self.at_op('?.'):
                safe = self.next().val == '?.'
                if self.at_op('@'):
                    e = self.make_context_ref(e, safe)
                    continue
                nm = self.expect_id()
                bt = self.typer.of(e)
                if bt.kind == 'array' and nm.lower() == 'length' and not safe:
                    e = mk(0x57, self.finish(e, 'container'), sub=0x01)
                    continue
                if bt.kind == 'struct' and not safe:
                    p = self.s.members(bt.obj).get(nm.lower()) if bt.obj is not None else None
                    if p is None:
                        raise CompileError(f'unknown struct member {nm} of {bt}')
                    e = mk(0x35, self.s.ref(p), self.s.ref(self.w.resolve(p.pkg, p.outer)), 0, 0, self.finish(e, 'container'))
                    if is_bool_prop(self.s, p):
                        e = mk(0x2D, e)
                    continue
                e = self.make_context(e, nm, bt, safe)
                continue
            if self.at_op('['):
                self.next()
                idx = self.expression('value')
                self.expect_op(']')
                bt = self.typer.of(e)
                if bt.kind == 'array':
                    e = mk(0x57, 0, self.finish(idx, 'value'), self.finish(e, 'container'), sub=0x00)
                else:
                    e = mk(0x1A, self.finish(idx, 'value'), self.finish(e, 'container'))
                continue
            return e

    def make_context_ref(self, obj, safe):
        ref = self.at_ref()
        m = self.s.obj(ref)
        bt = self.typer.of(obj)
        tok = 0x12 if bt.kind == 'class' else 0x19
        if self.at_op('('):
            a = self.args()
            params, ret = self.w.func_params(m) if m is not None and m.cls == 'Function' else ([], None)
            field = mk(0x1C, ref, self.finish_args(a, params))
            rref = self.s.ref(ret) if ret is not None else 0
        else:
            field = self.var_node(0x01, m)
            rref = ref
        if tok == 0x19 and bt.kind == 'interface' and not (obj.native is None and obj.tok == 0x4A):
            obj = mk(0x4A, obj)
        return mk(tok, 1 if safe else 0, self.finish(obj, 'container'), None, rref, 0, field)

    def make_context(self, obj, nm, bt, safe):
        cls = bt.obj if bt.kind in ('object', 'interface') else None
        tok = 0x19
        if bt.kind == 'class':
            tok = 0x12
            cls = bt.obj
        if self.at_op('('):
            m = self.s.members(cls).get(nm.lower()) if cls is not None else None
            a = self.args()
            if m is not None and m.cls == 'Function':
                st = self.w.struct(m)
                params, ret = self.w.func_params(m)
                if st.native and st.func_flags & FUNC_Final:
                    field = self.make_native_call(st.native, m, a)
                elif st.func_flags & FUNC_Final:
                    field = mk(0x1C, self.s.ref(m), self.finish_args(a, params))
                else:
                    field = mk(0x1B, self.name_tuple(m.name), self.finish_args(a, params))
                rref = self.s.ref(ret) if ret is not None else 0
            else:
                field = mk(0x1B, self.name_tuple(nm), self.finish_args(a, []))
                rref = 0
        else:
            m = self.s.members(cls).get(nm.lower()) if cls is not None else None
            if m is None or not m.cls.endswith('Property'):
                raise CompileError(f'unknown member {nm} of {bt}')
            field = self.var_node(0x01, m)
            owner = self.w.resolve(m.pkg, m.outer)
            rref = 0 if owner is not None and owner.name.startswith('__') else self.s.ref(m)
        if tok == 0x19 and bt.kind == 'interface' and not (obj.native is None and obj.tok == 0x4A):
            obj = mk(0x4A, obj)
        return mk(tok, 1 if safe else 0, self.finish(obj, 'container'), None, rref, 0, field)

    def universal(self):
        self.expect_op('#')
        nm = self.expect_id()
        if nm.lower().startswith('native') and nm[6:].isdigit():
            idx = int(nm[6:])
            a = self.args()
            return mk_native(idx, [self.finish(x, 'literal') for x in a])
        sub = None
        if '.' in nm or self.at_op('.'):
            if self.at_op('.'):
                self.next()
                subn = self.expect_id()
            else:
                nm, subn = nm.split('.', 1)
            sub = ARRAY_OP_BY_NAME.get(subn.lower())
            if sub is None:
                if subn.lower().startswith('op'):
                    sub = int(subn[2:], 16)
                else:
                    raise self.err(f'unknown array op {subn}')
            tok = 0x57
            lay = ARRAY_OPS[sub][1]
        else:
            tok = TOKEN_BY_NAME.get(nm.lower())
            if tok is None:
                raise self.err(f'unknown token {nm}')
            lay = TOKENS[tok][1]
        self.expect_op('(')
        vals = []
        first = True
        for c in lay:
            if c in 'TV':
                vals.append(None)
                continue
            if not first:
                self.expect_op(',')
            first = False
            vals.append(self.univ_operand(c))
        self.expect_op(')')
        n = mk(tok, *vals, sub=sub)
        n.ops = [(c, v) for c, v in n.ops]
        return n

    def univ_operand(self, c):
        if c == 'E':
            return self.finish(self.expression('value'), 'literal')
        if c == 'R':
            if self.at_op('@'):
                return self.at_ref()
            t = self.next()
            return t.val
        if c == 'N':
            return self.name_lit()
        if c in 'BWIQ':
            t = self.next()
            if t.kind != 'int':
                raise self.err('expected integer')
            return t.val
        if c in 'SJ':
            if self.at('id', '_'):
                self.next()
                return None
            if self.at('id'):
                return ('label', self.next().val)
            return self.next().val
        if c == 'F':
            if self.at_kw('asfloat'):
                self.next()
                v = self._const_list(1, int)[0]
                return struct.unpack('<f', struct.pack('<I', v & 0xFFFFFFFF))[0]
            return float(self.next().val)
        if c in 'ZU':
            return self.next().val
        if c == 'P':
            self.expect_op('[')
            out = []
            while not self.at_op(']'):
                out.append(self.finish(self.expression('value'), 'literal'))
                if self.at_op(','):
                    self.next()
            self.next()
            return out
        if c == 'C':
            self.expect_op('(')
            if self.at('id', 'default'):
                self.next()
                j = 0xFFFF
                e = None
            else:
                j = self.univ_operand('J')
                self.expect_op(',')
                e = self.finish(self.expression('value'), 'literal')
            self.expect_op(')')
            return (j, e)
        if c == 'L':
            self.expect_op('[')
            out = []
            while not self.at_op(']'):
                self.expect_op('(')
                nm = self.name_lit()
                self.expect_op(',')
                off = self.next().val
                self.expect_op(')')
                out.append((nm, off))
                if self.at_op(','):
                    self.next()
            self.next()
            return out
        raise self.err(f'bad operand kind {c}')

    # ------------- implicit wrapping rules -------------
    def finish(self, n, slot):
        if n.native is None and n.tok == 0x5E:
            return n
        force = getattr_force(n)
        if slot == 'lvalue':
            mark_modify(n)
        want = slot == 'value' and chain_has_context(n)
        if force == 'rv':
            want = True
        elif force == 'raw':
            want = False
        if want:
            return mk(0x5E, n)
        return n


def mark_modify(n):
    while n.native is None and n.tok in (0x5E, 0x2D):
        n = n.ops[0][1]
    if n.native is None and n.tok == 0x35:
        n.ops[3] = ('B', 1)
        mark_modify(n.ops[4][1])
    elif n.native is None and n.tok in (0x19, 0x12):
        f = n.ops[5][1]
        while f.native is None and f.tok == 0x2D:
            f = f.ops[0][1]
        if f.native is None and f.tok in (0x01, 0x02):
            n.ops[3] = ('R', 0)


_force = {}


def setattr_force(n, v):
    _force[id(n)] = (n, v)


def getattr_force(n):
    x = _force.get(id(n))
    return x[1] if x and x[0] is n else None


CLOSURE_SCOPE = [None]


def is_closure_context(n):
    sc = CLOSURE_SCOPE[0]
    if sc is None:
        return False
    f = n.ops[5][1]
    while f.native is None and f.tok == 0x2D:
        f = f.ops[0][1]
    if f.native is not None or f.tok != 0x01:
        return False
    o = sc.obj(f.ops[0][1])
    if o is None:
        return False
    owner = sc.w.resolve(o.pkg, o.outer)
    return owner is not None and owner.name.startswith('__')


def chain_has_context(n):
    if n.native is not None:
        return False
    t = n.tok
    if t in (0x19, 0x12):
        return not is_closure_context(n)
    if t == 0x35:
        return chain_has_context(n.ops[4][1])
    if t == 0x2D:
        return chain_has_context(n.ops[0][1])
    if t == 0x1A:
        return chain_has_context(n.ops[1][1])
    if t == 0x57 and n.sub == 0x00:
        return chain_has_context(n.ops[2][1])
    if t == 0x57 and n.sub == 0x01:
        return chain_has_context(n.ops[0][1])
    return False


class Assembler:
    """Encodes statement nodes, resolving labels (J) and auto skips (S = None)."""

    def __init__(self):
        self.out = bytearray()
        self.m = 0
        self.patches = []
        self.label_mem = {}

    def put(self, bs, mem=None):
        self.out += bs
        self.m += len(bs) if mem is None else mem

    def node(self, n):
        n.disk, n.mem = len(self.out), self.m
        if n.native is not None:
            if n.native >= 0x100 or n.native < 0x80:
                self.put(bytes([0x70 | (n.native >> 8), n.native & 0xFF]))
            else:
                self.put(bytes([n.native]))
            self.operand('P', n.ops[0][1], n, 0)
        else:
            self.put(bytes([n.tok]))
            if n.sub is not None:
                self.put(bytes([n.sub]))
            pending = []
            op_start, op_end = [], []
            for i, (c, v) in enumerate(n.ops):
                op_start.append(self.m)
                if c == 'S' and v is None:
                    pending.append((len(self.out), i))
                    self.put(b'\0\0')
                else:
                    self.operand(c, v, n, i)
                op_end.append(self.m)
            for pos, i in pending:
                if n.tok in (0x19, 0x12):
                    span = op_end[5] - op_start[5]
                elif n.tok == 0x45:
                    span = op_end[i + 1] - op_start[i + 1]
                elif n.tok == 0x18:
                    span = self.m - op_end[i] + 1
                else:
                    span = self.m - op_end[i]
                struct.pack_into('<H', self.out, pos, span)
        n.disk_end, n.mem_end = len(self.out), self.m

    def operand(self, c, v, n, i):
        if c == 'E':
            self.node(v)
        elif c == 'R':
            self.put(struct.pack('<i', v), 8)
        elif c == 'N':
            self.put(struct.pack('<ii', *v))
        elif c == 'B':
            self.put(bytes([v & 0xFF]))
        elif c in 'WS':
            self.put(struct.pack('<H', v & 0xFFFF))
        elif c == 'J':
            if isinstance(v, tuple):
                self.patches.append((len(self.out), v[1]))
                self.put(b'\0\0')
            else:
                self.put(struct.pack('<H', v & 0xFFFF))
        elif c == 'I':
            self.put(struct.pack('<i', v))
        elif c == 'Q':
            self.put(struct.pack('<q', v))
        elif c == 'F':
            self.put(struct.pack('<f', v))
        elif c == 'Z':
            self.put(v.encode('latin-1') + b'\0')
        elif c == 'U':
            self.put(v.encode('utf-16le') + b'\0\0')
        elif c == 'P':
            for x in v:
                self.node(x)
            self.put(b'\x16')
        elif c == 'T':
            self.put(b'\x16')
        elif c == 'V':
            self.put(b'\x15')
        elif c == 'C':
            j, e = v
            if isinstance(j, tuple):
                self.patches.append((len(self.out), j[1]))
                self.put(b'\0\0')
            else:
                self.put(struct.pack('<H', j & 0xFFFF))
            if e is not None:
                self.node(e)
        elif c == 'L':
            for nm, off in v:
                self.put(struct.pack('<iiI', nm[0], nm[1], off))


def assemble(stmts, labels):
    a = Assembler()
    stmt_mem = []
    for s in stmts:
        stmt_mem.append(a.m)
        a.node(s)
    end_mem = a.m
    for pos, lab in a.patches:
        if lab not in labels:
            raise CompileError(f'undefined label {lab}')
        k = labels[lab]
        target = stmt_mem[k] if k < len(stmt_mem) else end_mem
        struct.pack_into('<H', a.out, pos, target)
    return bytes(a.out), a.m


def compile_body(world, func, src, optable=None, append_eos=True, allow_add=True):
    scope = Scope(world, func)
    scope.allow_add = allow_add
    p = Parser(scope, src, optable or OperatorTable(world))
    stmts, labels = p.parse_body()
    if not p.at('eof'):
        raise p.err('trailing input')
    stmts = [p.finish(s, 'stmt') for s in stmts]
    if append_eos:
        stmts.append(mk(END_OF_SCRIPT))
    return assemble(stmts, labels)


def compile_expr(scope, src, optable, slot='value'):
    p = Parser(scope, src, optable)
    e = p.expression(slot if slot != 'stmt' else 'stmt') if slot != 'stmt' else p.statement()
    if not p.at('eof'):
        raise p.err('trailing input')
    if slot != 'stmt':
        e = p.finish(e, slot)
    return e
