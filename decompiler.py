import re
import struct
from bytecode import decode, Node
from opcodes import TOKENS, ARRAY_OPS
from lexer import escape, SyntaxErr
from compiler import (Scope, Parser, OperatorTable, Assembler, CompileError, Typer,
                      chain_has_context, BINARY_PREC)
from model import (CPF_OutParm, CPF_ReturnParm, CPF_OptionalParm, CPF_Parm, FUNC_Operator,
                   FUNC_PreOperator, FUNC_Final, FUNC_Native, FUNC_Static, FUNC_Event, FUNC_Simulated,
                   FUNC_Exec, FUNC_Iterator, FUNC_Latent, FUNC_Delegate)

_IDENT = re.compile(r'^[A-Za-z_][A-Za-z0-9_]*$')

CASTS = {
    0x39: 'vector', 0x3A: 'int', 0x3B: 'bool', 0x3C: 'float', 0x3D: 'byte', 0x3E: 'bool', 0x3F: 'float',
    0x40: 'byte', 0x41: 'int', 0x42: 'float', 0x43: 'byte', 0x44: 'int', 0x45: 'bool', 0x47: 'bool',
    0x48: 'bool', 0x49: 'byte', 0x4A: 'int', 0x4B: 'bool', 0x4C: 'float', 0x4D: 'vector', 0x4E: 'rotator',
    0x4F: 'bool', 0x50: 'rotator', 0x51: 'bool', 0x52: 'string', 0x53: 'string', 0x54: 'string',
    0x55: 'string', 0x56: 'string', 0x57: 'string', 0x58: 'string', 0x59: 'string', 0x5A: 'string',
    0x60: 'name',
}


def fmt_float(v):
    b = struct.pack('<f', v)
    if v != v or v in (float('inf'), float('-inf')) or (v == 0 and b != b'\0\0\0\0'):
        return f'asfloat(0x{struct.unpack("<I", b)[0]:08x})'
    for p in range(1, 10):
        s = f'{v:.{p}g}'
        if struct.pack('<f', float(s)) == b:
            break
    if 'e' not in s and '.' not in s and 'inf' not in s:
        s += '.0'
    if 'e' in s and '.' not in s.split('e')[0]:
        m, e = s.split('e')
        s = m + '.0e' + e
    return s


class Decompiler:
    def __init__(self, world, optable=None):
        self.w = world
        self.ops = optable or OperatorTable(world)
        self.stats = {'nodes': 0, 'universal': 0}
        self.ustats = {}

    # ---------------------------------------------------------------
    def decompile(self, func, verify=True):
        self.f = func
        self.scope = Scope(self.w, func)
        from compiler import CLOSURE_SCOPE
        CLOSURE_SCOPE[0] = self.scope
        self.typer = Typer(self.scope)
        script = self.w.script(func)
        self.script = script
        stmts, _, _ = decode(script)
        self.labels = {}
        targets = set()
        for s in stmts:
            self._collect_targets(s, targets)
        starts = {s.mem for s in stmts}
        end_mem = stmts[-1].mem_end if stmts else 0
        for t in sorted(targets):
            self.labels[t] = f'L_{t:04X}'
        self.label_values = {v: k for k, v in self.labels.items()}
        lines = []
        body = stmts[:-1] if stmts and stmts[-1].tok == 0x4C and stmts[-1].native is None else stmts
        for s in body:
            if s.mem in self.labels:
                lines.append(f'{self.labels[s.mem]}:')
            lines.append('    ' + self.stmt_text(s))
        if end_mem in self.labels and (not stmts or stmts[-1].mem in self.labels and stmts[-1].mem == end_mem):
            pass
        if stmts and stmts[-1].mem in self.labels and body is not stmts:
            lines.append(f'{self.labels[stmts[-1].mem]}:')
        missing = [t for t in targets if t not in starts and t != (stmts[-1].mem if stmts else 0)]
        return self.header() + '\n{\n' + '\n'.join(lines) + '\n}\n', missing

    def header(self):
        f = self.f
        w = self.w
        kind = 'state' if f.cls == 'State' else 'function'
        path = f.pkg.obj_path(f.index)
        out = []
        if f.cls == 'Function':
            st = w.struct(f)
            params, ret = w.func_params(f)
            flags = []
            for bit, nm in ((FUNC_Static, 'static'), (FUNC_Final, 'final'), (FUNC_Native, 'native'),
                            (FUNC_Simulated, 'simulated'), (FUNC_Event, 'event'), (FUNC_Exec, 'exec'),
                            (FUNC_Iterator, 'iterator'), (FUNC_Latent, 'latent'), (FUNC_Delegate, 'delegate'),
                            (FUNC_Operator, 'operator')):
                if st.func_flags & bit:
                    flags.append(nm)
            if st.native:
                flags.append(f'native({st.native})')
            ps = []
            for p in params:
                pi = w.prop(p)
                q = []
                if pi.flags & CPF_OptionalParm:
                    q.append('optional')
                if pi.flags & CPF_OutParm:
                    q.append('out')
                ps.append(' '.join(q + [w.type_name(p), p.name]))
            rt = w.type_name(ret) + ' ' if ret is not None else ''
            locs = [c for c in w.children(f) if c.cls.endswith('Property') and not (w.prop(c).flags & CPF_Parm)]
            out.append(f'// {" ".join(flags)} {rt}{f.name}({", ".join(ps)})'.replace('//  ', '// '))
            for l in locs:
                out.append(f'//   local {w.type_name(l)} {l.name};')
            out.append(f'// flags=0x{st.func_flags:X} mem={st.script_mem} disk={st.script_disk}')
        return '\n'.join(out) + f'\n{kind} {path}'

    def _collect_targets(self, n, acc):
        lay = n.layout()
        for c, v in n.ops:
            if c == 'J':
                acc.add(v)
            elif c == 'C' and v[0] != 0xFFFF:
                acc.add(v[0])
        for ch in n.children():
            self._collect_targets(ch, acc)

    # ---------------------------------------------------------------
    def label(self, v):
        return self.labels.get(v, str(v))

    def stmt_text(self, n):
        if n.native is None:
            t = n.tok
            if t == 0x06:
                return f'goto {self.label(n.ops[0][1])};'
            if t == 0x07:
                return f'ifnot ({self.expr(n.ops[1][1], "value")}) goto {self.label(n.ops[0][1])};'
            if t == 0x04:
                e = n.ops[0][1]
                if e.native is None and e.tok == 0x0B:
                    return 'return;'
                if e.native is None and e.tok == 0x3A:
                    _, ret = self.w.func_params(self.f)
                    if ret is not None and self.scope.ref(ret) == e.ops[0][1]:
                        return 'return implicit;'
                return f'return {self.expr(e, "value")};'
            if t == 0x08:
                return 'stop;'
            if t == 0x31:
                return 'iternext;'
            if t == 0x30:
                return 'iterpop;'
            if t == 0x0A:
                j, e = n.ops[0][1]
                txt = 'case default;' if j == 0xFFFF else f'case ({self.expr(e, "literal")}) next {self.label(j)};'
                if self.check(txt, n, 'stmt'):
                    return txt
            if t == 0x47:
                txt = f'defaultparm({self.expr(n.ops[1][1], "value")});'
                if self.check(txt, n, 'stmt'):
                    return txt
            if t == 0x2F:
                txt = f'foreach {self.expr(n.ops[0][1], "value")} until {self.label(n.ops[1][1])};'
                if self.check(txt, n, 'stmt'):
                    return txt
        return self.expr(n, 'stmt') + ';'

    # ---------------------------------------------------------------
    def check(self, text, n, slot):
        try:
            p = Parser(self.scope, text, self.ops)
            if slot == 'stmt':
                e = p.statement() if text.rstrip().endswith(';') else p.expression('stmt')
            else:
                e = p.expression(slot)
                e = p.finish(e, slot)
            if not p.at('eof'):
                return False
            a = Assembler()
            a.node(e)
            for pos, lab in a.patches:
                if lab not in self.label_values:
                    return False
                struct.pack_into('<H', a.out, pos, self.label_values[lab])
            return bytes(a.out) == self.script[n.disk:n.disk_end]
        except (CompileError, SyntaxErr, KeyError, IndexError, TypeError, ValueError, AttributeError):
            return False

    def expr(self, n, slot):
        self.stats['nodes'] += 1
        if n.native is None and n.tok == 0x5E:
            inner = n.ops[0][1]
            islot = 'lvalue' if slot == 'lvalue' else 'inner'
            if slot == 'value' and chain_has_context(inner):
                return self.expr(inner, islot)
            return f'rv({self.expr(inner, islot)})'
        if slot == 'value' and chain_has_context(n):
            return f'raw({self.expr(n, "inner")})'
        for cand in self.sugar(n, slot):
            if cand is not None and self.check(cand, n, slot):
                return cand
        self.stats['universal'] += 1
        self.ustats[n.name] = self.ustats.get(n.name, 0) + 1
        u = self.universal(n, auto=True)
        if self.check(u, n, slot):
            return u
        return self.universal(n, auto=False)

    def child_slot(self, parent, kind, idx=None, param=None):
        return kind

    # ---------------------------------------------------------------
    def ref_text(self, ref):
        if ref == 0:
            return '@None'
        pk = self.scope.pkg
        path = pk.obj_path(ref)
        try:
            o = self.scope.by_path(path)
            ok = o is not None and self.scope.ref(o) == ref
        except CompileError:
            ok = False
        if not ok:
            return f'@#{ref}'
        if all(_IDENT.match(p) for p in path.split('.')):
            return '@' + path
        return "@'" + escape(path, "'") + "'"

    def name_text(self, nm):
        idx, num = nm
        s = "'" + escape(self.scope.pkg.names[idx], "'") + "'"
        return s + (f'#{num}' if num else '')

    def universal(self, n, auto=True):
        if n.native is not None:
            return f'#Native{n.native}(' + ', '.join(self.expr(a, 'literal') for a in n.ops[0][1]) + ')'
        name = TOKENS[n.tok][0]
        if n.tok == 0x57:
            name += '.' + ARRAY_OPS[n.sub][0]
        parts = []
        for c, v in n.ops:
            if c in 'TV':
                continue
            parts.append(self.operand_text(c, v, auto))
        return f'#{name}(' + ', '.join(parts) + ')'

    def operand_text(self, c, v, auto):
        if c == 'E':
            return self.expr(v, 'literal')
        if c == 'R':
            return self.ref_text(v)
        if c == 'N':
            return self.name_text(v)
        if c in 'BWIQ':
            return str(v)
        if c == 'S':
            return '_' if auto else str(v)
        if c == 'J':
            return self.label(v)
        if c == 'F':
            return fmt_float(v)
        if c == 'Z':
            return '"' + escape(v) + '"'
        if c == 'U':
            return 'u"' + escape(v) + '"'
        if c == 'P':
            return '[' + ', '.join(self.expr(x, 'literal') for x in v) + ']'
        if c == 'C':
            if v[0] == 0xFFFF:
                return '(default)'
            return f'({self.label(v[0])}, {self.expr(v[1], "literal")})'
        if c == 'L':
            return '[' + ', '.join(f'({self.name_text(nm)}, {off})' for nm, off in v) + ']'
        raise ValueError(c)

    # ---------------------------------------------------------------
    def args_text(self, args, params):
        out = []
        for i, a in enumerate(args):
            p = params[i] if params and i < len(params) else None
            pi = self.w.prop(p) if p is not None else None
            slot = 'lvalue' if (pi is not None and pi.flags & CPF_OutParm) else 'value'
            if a.native is None and a.tok == 0x48:
                out.append('_')
            else:
                out.append(self.expr(a, slot))
        return out

    def call_texts(self, prefix, args, params):
        full = self.args_text(args, params)
        yield f'{prefix}(' + ', '.join(full) + ')'

    def paren(self, n, slot):
        t = self.expr(n, slot)
        if n.native is not None:
            f = self.w.natives.get(n.native)
            st = self.w.struct(f) if f else None
            if st and st.func_flags & FUNC_Operator:
                return '(' + t + ')'
        if t.startswith('-') or ' ' in t and not t.startswith('#') and not t.startswith('"'):
            return '(' + t + ')'
        return t

    def sugar(self, n, slot):
        w = self.w
        s = self.scope
        if n.native is not None:
            f = w.natives.get(n.native)
            if f is None:
                return
            st = w.struct(f)
            params, _ = w.func_params(f)
            args = n.ops[0][1]
            if st.func_flags & FUNC_Operator and st.friendly and not _IDENT.match(st.friendly):
                sym = st.friendly
                if len(args) == 2:
                    a0 = args[0]
                    a1 = args[1]
                    if a1.native is None and a1.tok == 0x18 and f.name in ('AndAnd_BoolBool', 'OrOr_BoolBool'):
                        a1 = a1.ops[1][1]
                    sl = [('lvalue' if (w.prop(p).flags & CPF_OutParm) else 'value') for p in params]
                    yield f'{self.paren(a0, sl[0])} {sym} {self.paren(a1, sl[1])}'
                elif len(args) == 1:
                    sl = 'lvalue' if (w.prop(params[0]).flags & CPF_OutParm) else 'value'
                    if st.func_flags & FUNC_PreOperator:
                        yield f'{sym}{self.paren(args[0], sl)}'
                        yield f'{sym}({self.expr(args[0], sl)})'
                    else:
                        yield f'{self.paren(args[0], sl)}{sym}'
            yield from self.call_texts(f.name, args, params)
            return
        t = n.tok
        ops = n.ops
        if t in (0x01, 0x2B, 0x46, 0x29):
            o = s.obj(ops[0][1])
            if o is not None:
                yield o.name
            return
        if t == 0x02:
            o = s.obj(ops[0][1])
            if o is not None:
                yield f'default.{o.name}'
            return
        if t == 0x2D:
            inner = ops[0][1]
            r = self.raw_text(inner, slot)
            if r is not None:
                yield r
            yield self.expr(inner, 'inner')
            return
        if t in (0x0F, 0x14, 0x44):
            yield f'{self.expr(ops[0][1], "lvalue")} = {self.expr(ops[1][1], "value")}'
            return
        if t in (0x52, 0x51):
            op = '+=' if t == 0x52 else '-='
            yield f'{self.expr(ops[0][1], "value")} {op} {self.expr(ops[1][1], "value")}'
            return
        if t == 0x49 or (t == 0x43 and ops[1][1] == 0):
            nm = s.pkg.names[ops[0][1][0]] if not ops[0][1][1] else None
            if nm:
                yield nm
            return
        if t == 0x42:
            p = s.obj(ops[1][1])
            if p is not None:
                pi = w.prop(p)
                fn = w.resolve(p.pkg, pi.ref) if pi and pi.ref else None
                params = w.func_params(fn)[0] if fn is not None else []
                yield from self.call_texts(p.name, ops[3][1], params)
            return
        if t == 0x25:
            yield '0'
            return
        if t == 0x26:
            yield '1'
            return
        if t == 0x2C:
            yield str(ops[0][1])
            return
        if t == 0x1D:
            yield str(ops[0][1])
            yield f'{ops[0][1]}i'
            return
        if t == 0x24:
            yield f'{ops[0][1]}b'
            return
        if t == 0x59:
            yield f'{ops[0][1]}q'
            return
        if t == 0x60:
            yield f'{ops[0][1]}s'
            return
        if t == 0x1E:
            yield fmt_float(ops[0][1])
            return
        if t == 0x1F:
            yield '"' + escape(ops[0][1]) + '"'
            return
        if t == 0x34:
            yield 'u"' + escape(ops[0][1]) + '"'
            return
        if t == 0x21:
            yield self.name_text(ops[0][1])
            return
        if t == 0x27:
            yield 'true'
            return
        if t == 0x28:
            yield 'false'
            return
        if t == 0x2A:
            yield 'None'
            return
        if t == 0x17:
            yield 'self'
            return
        if t == 0x0B:
            yield 'nothing'
            return
        if t == 0x3F:
            yield 'emptydelegate'
            return
        if t == 0x23:
            yield 'vect(' + ', '.join(fmt_float(v) for _, v in ops) + ')'
            return
        if t == 0x22:
            yield 'rot(' + ', '.join(str(v) for _, v in ops) + ')'
            return
        if t == 0x20:
            o = s.obj(ops[0][1])
            if o is not None:
                path = s.pkg.obj_path(ops[0][1])
                if all(_IDENT.match(p) for p in path.split('.')) or True:
                    yield f"{o.cls}'{escape(path, chr(39))}'"
            return
        if t == 0x1C:
            f = s.obj(ops[0][1])
            if f is not None:
                params, _ = w.func_params(f) if f.cls == 'Function' else ([], None)
                yield from self.call_texts(f.name, ops[1][1], params)
                yield from self.call_texts(self.ref_text(ops[0][1]), ops[1][1], params)
            return
        if t == 0x1B:
            nm = s.pkg.names[ops[0][1][0]] if not ops[0][1][1] else None
            if nm:
                f = s.lookup(nm)
                params = w.func_params(f)[0] if f is not None and f.cls == 'Function' else []
                yield from self.call_texts(nm, ops[1][1], params)
                yield from self.call_texts('virtual ' + nm, ops[1][1], params)
            return
        if t == 0x37:
            nm = s.pkg.names[ops[0][1][0]]
            yield from self.call_texts('global.' + nm, ops[1][1], [])
            return
        if t in (0x19, 0x12):
            flag, obj, _, _, _, field = [v for _, v in ops]
            if obj.native is None and obj.tok == 0x4A:
                base = self.expr(obj.ops[0][1], 'container')
            else:
                base = self.expr(obj, 'container')
            if obj.native is not None or (obj.tok not in (0x01, 0x2B, 0x46, 0x29, 0x17, 0x19, 0x12, 0x20, 0x5E, 0x35, 0x57, 0x1A, 0x2D, 0x02, 0x1C, 0x1B)):
                base = f'({base})'
            dot = '?.' if flag else '.'
            ftxt = self.field_text(field, obj)
            if ftxt is not None:
                yield f'{base}{dot}{ftxt}'
            q = self.qualified_field(field)
            if q is not None:
                yield f'{base}{dot}{q}'
            return
        if t == 0x35:
            o = s.obj(ops[0][1])
            base = self.expr(ops[4][1], 'lvalue' if slot == 'lvalue' else 'container')
            if o is not None:
                yield f'{base}.{o.name}'
            return
        if t == 0x57 and n.sub == 0x00:
            yield f'{self.expr(ops[2][1], "container")}[{self.expr(ops[1][1], "value")}]'
            return
        if t == 0x57 and n.sub == 0x01:
            yield f'{self.expr(ops[0][1], "container")}.Length'
            return
        if t == 0x1A:
            yield f'{self.expr(ops[1][1], "container")}[{self.expr(ops[0][1], "value")}]'
            return
        if t == 0x2E:
            o = s.obj(ops[0][1])
            if o is not None:
                yield f'{o.name}({self.expr(ops[1][1], "value")})'
            return
        if t == 0x38:
            from compiler import CAST_STD
            nm = CAST_STD.get(ops[0][1], (None, None))[1]
            if nm:
                yield f'{nm}({self.expr(ops[1][1], "value")})'
            return
        if t == 0x45:
            c, a, b = ops[0][1], ops[2][1], ops[4][1]
            yield f'({self.expr(c, "value")}) ? {self.paren(a, "value")} : {self.paren(b, "value")}'
            return
        if t == 0x04:
            e = ops[0][1]
            yield f'return {self.expr(e, "value")}'
            return

    def raw_text(self, n, slot):
        if n.native is not None:
            return None
        t = n.tok
        if t in (0x01, 0x2B, 0x46, 0x29):
            o = self.scope.obj(n.ops[0][1])
            return o.name if o is not None else None
        if t == 0x02:
            o = self.scope.obj(n.ops[0][1])
            return f'default.{o.name}' if o is not None else None
        if t in (0x35, 0x19, 0x12):
            for c in self.sugar(n, slot):
                return c
        return None

    def qualified_field(self, field):
        if field.native is None and field.tok == 0x2D:
            field = field.ops[0][1]
        if field.native is None and field.tok == 0x01:
            return self.ref_text(field.ops[0][1])
        if field.native is None and field.tok == 0x1C:
            f = self.scope.obj(field.ops[0][1])
            params = self.w.func_params(f)[0] if f is not None and f.cls == 'Function' else []
            return self.ref_text(field.ops[0][1]) + '(' + ', '.join(self.args_text(field.ops[1][1], params)) + ')'
        return None

    def field_text(self, field, obj):
        if field.native is None and field.tok in (0x01, 0x02):
            o = self.scope.obj(field.ops[0][1])
            return o.name if o is not None else None
        if field.native is None and field.tok == 0x2D:
            return self.field_text(field.ops[0][1], obj)
        if field.native is None and field.tok in (0x1B, 0x1C):
            if field.tok == 0x1B:
                nm = self.scope.pkg.names[field.ops[0][1][0]]
                f = None
            else:
                f = self.scope.obj(field.ops[0][1])
                nm = f.name if f is not None else None
            if nm is None:
                return None
            if f is None:
                bt = self.typer.of(obj)
                cls = bt.obj if bt.kind in ('object', 'interface', 'class') else None
                m = self.scope.members(cls).get(nm.lower()) if cls is not None else None
                f = m if m is not None and m.cls == 'Function' else None
            params = self.w.func_params(f)[0] if f is not None else []
            return f'{nm}(' + ', '.join(self.args_text(field.ops[1][1], params)) + ')'
        if field.native is not None:
            f = self.w.natives.get(field.native)
            if f is None:
                return None
            params = self.w.func_params(f)[0]
            return f'{f.name}(' + ', '.join(self.args_text(field.ops[0][1], params)) + ')'
        return None
