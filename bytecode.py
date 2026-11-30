import struct
from opcodes import (TOKENS, ARRAY_OPS, EXT_NATIVE_FIRST, FIRST_NATIVE,
                     END_OF_SCRIPT, END_PARMS, END_PARM_VALUE)


class DecodeError(Exception):
    pass


class Node:
    __slots__ = ('tok', 'sub', 'ops', 'disk', 'mem', 'disk_end', 'mem_end', 'native')

    def __init__(self, tok):
        self.tok = tok
        self.sub = None
        self.ops = []
        self.native = None

    @property
    def name(self):
        if self.native is not None:
            return 'Native'
        n = TOKENS.get(self.tok, (f'Unknown{self.tok:02X}',))[0]
        if self.tok == 0x57 and self.sub is not None:
            n += '.' + ARRAY_OPS.get(self.sub, (f'Op{self.sub:02X}',))[0]
        return n

    def layout(self):
        if self.native is not None:
            return 'P'
        lay = TOKENS[self.tok][1]
        if lay == 'D':
            return ARRAY_OPS[self.sub][1]
        return lay

    def children(self):
        for kind, v in self.ops:
            if kind == 'E':
                yield v
            elif kind == 'P':
                yield from v
            elif kind == 'C' and v[1] is not None:
                yield v[1]


class Decoder:
    def __init__(self, data):
        self.b = data
        self.p = 0
        self.m = 0

    def _take(self, n, mem=None):
        if self.p + n > len(self.b):
            raise DecodeError(f'read past end at {self.p}')
        v = self.b[self.p:self.p + n]
        self.p += n
        self.m += n if mem is None else mem
        return v

    def u8(self):
        return self._take(1)[0]

    def u16(self):
        return struct.unpack('<H', self._take(2))[0]

    def i32(self):
        return struct.unpack('<i', self._take(4))[0]

    def ref(self):
        return struct.unpack('<i', self._take(4, 8))[0]

    def peek(self):
        if self.p >= len(self.b):
            raise DecodeError('unexpected end of script')
        return self.b[self.p]

    def expr(self):
        start_p, start_m = self.p, self.m
        t = self.u8()
        n = Node(t)
        n.disk, n.mem = start_p, start_m
        if t >= FIRST_NATIVE:
            n.native = t
            n.ops = [('P', self.params())]
        elif t >= EXT_NATIVE_FIRST:
            n.native = ((t & 0x0F) << 8) | self.u8()
            n.ops = [('P', self.params())]
        else:
            if t not in TOKENS:
                raise DecodeError(f'unknown token 0x{t:02X} at {start_p}')
            lay = TOKENS[t][1]
            if lay == 'D':
                n.sub = self.u8()
                if n.sub not in ARRAY_OPS:
                    raise DecodeError(f'unknown dynarray op 0x{n.sub:02X} at {start_p}')
                lay = ARRAY_OPS[n.sub][1]
            for c in lay:
                n.ops.append((c, self.operand(c, start_p)))
        n.disk_end, n.mem_end = self.p, self.m
        return n

    def operand(self, c, at):
        if c == 'E':
            return self.expr()
        if c == 'R':
            return self.ref()
        if c == 'N':
            return (self.i32(), self.i32())
        if c == 'B':
            return self.u8()
        if c in 'WSJ':
            return self.u16()
        if c == 'I':
            return self.i32()
        if c == 'Q':
            return struct.unpack('<q', self._take(8))[0]
        if c == 'F':
            return struct.unpack('<f', self._take(4))[0]
        if c == 'Z':
            s = bytearray()
            while True:
                ch = self.u8()
                if ch == 0:
                    return bytes(s).decode('latin-1')
                s.append(ch)
        if c == 'U':
            s = bytearray()
            while True:
                ch = self._take(2)
                if ch == b'\0\0':
                    return bytes(s).decode('utf-16le')
                s += ch
        if c == 'P':
            return self.params()
        if c == 'T':
            if self.u8() != END_PARMS:
                raise DecodeError(f'expected 0x16 at {self.p - 1} (node at {at})')
            return None
        if c == 'V':
            if self.u8() != END_PARM_VALUE:
                raise DecodeError(f'expected 0x15 at {self.p - 1} (node at {at})')
            return None
        if c == 'C':
            j = self.u16()
            return (j, None if j == 0xFFFF else self.expr())
        if c == 'L':
            labels = []
            while True:
                nm = (self.i32(), self.i32())
                off = struct.unpack('<I', self._take(4))[0]
                labels.append((nm, off))
                if off == 0xFFFF or len(labels) > 4096:
                    return labels
        raise DecodeError(f'bad layout char {c}')

    def params(self):
        out = []
        while self.peek() != END_PARMS:
            out.append(self.expr())
        self._take(1)
        return out


def decode(script):
    d = Decoder(script)
    stmts = []
    while d.p < len(script):
        n = d.expr()
        stmts.append(n)
        if n.tok == END_OF_SCRIPT and n.native is None:
            break
    return stmts, d.p, d.m


class Encoder:
    def __init__(self):
        self.out = bytearray()
        self.m = 0

    def put(self, bs, mem=None):
        self.out += bs
        self.m += len(bs) if mem is None else mem

    def expr(self, n):
        n.disk, n.mem = len(self.out), self.m
        if n.native is not None:
            if n.native >= 0x100 or n.native < FIRST_NATIVE:
                self.put(bytes([EXT_NATIVE_FIRST | (n.native >> 8), n.native & 0xFF]))
            else:
                self.put(bytes([n.native]))
        else:
            self.put(bytes([n.tok]))
            if n.sub is not None:
                self.put(bytes([n.sub]))
        for c, v in n.ops:
            self.operand(c, v)
        n.disk_end, n.mem_end = len(self.out), self.m

    def operand(self, c, v):
        if c == 'E':
            self.expr(v)
        elif c == 'R':
            self.put(struct.pack('<i', v), 8)
        elif c == 'N':
            self.put(struct.pack('<ii', *v))
        elif c == 'B':
            self.put(bytes([v & 0xFF]))
        elif c in 'WSJ':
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
                self.expr(x)
            self.put(bytes([END_PARMS]))
        elif c == 'T':
            self.put(bytes([END_PARMS]))
        elif c == 'V':
            self.put(bytes([END_PARM_VALUE]))
        elif c == 'C':
            self.put(struct.pack('<H', v[0]))
            if v[1] is not None:
                self.expr(v[1])
        elif c == 'L':
            for nm, off in v:
                self.put(struct.pack('<iiI', nm[0], nm[1], off))


def encode(stmts):
    e = Encoder()
    for s in stmts:
        e.expr(s)
    return bytes(e.out), e.m
