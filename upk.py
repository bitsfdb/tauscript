import collections
import re
import struct
import zlib
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes

from keys import PACKAGE_KEY

RL_KEY = PACKAGE_KEY
TAG = 0x9E2A83C1


class Reader:
    def __init__(self, data, pos=0):
        self.d = data
        self.p = pos

    def u8(self):
        v = self.d[self.p]; self.p += 1; return v

    def u16(self):
        v = struct.unpack_from('<H', self.d, self.p)[0]; self.p += 2; return v

    def i32(self):
        v = struct.unpack_from('<i', self.d, self.p)[0]; self.p += 4; return v

    def u32(self):
        v = struct.unpack_from('<I', self.d, self.p)[0]; self.p += 4; return v

    def i64(self):
        v = struct.unpack_from('<q', self.d, self.p)[0]; self.p += 8; return v

    def u64(self):
        v = struct.unpack_from('<Q', self.d, self.p)[0]; self.p += 8; return v

    def f32(self):
        v = struct.unpack_from('<f', self.d, self.p)[0]; self.p += 4; return v

    def raw(self, n):
        v = self.d[self.p:self.p + n]; self.p += n; return bytes(v)

    def fstring(self):
        n = self.i32()
        if n == 0:
            return ''
        if n > 0:
            return self.raw(n)[:-1].decode('latin-1')
        return self.raw(-n * 2)[:-2].decode('utf-16le')


class Import:
    __slots__ = ('class_package', 'class_name', 'outer', 'name')


class Export:
    __slots__ = ('index', 'class_index', 'super_index', 'outer', 'name', 'archetype',
                 'flags', 'serial_size', 'serial_offset', 'export_flags', 'net_counts',
                 'guid', 'package_flags', 'table_pos')


class Package:
    def __init__(self, path, key=RL_KEY):
        self.path = path
        raw = open(path, 'rb').read()
        self.raw = raw
        r = Reader(raw)
        if r.u32() != TAG:
            raise ValueError('not a UE3 package')
        self.version = r.u16()
        self.licensee = r.u16()
        self.total_header_size = r.i32()
        self.folder = r.fstring()
        self.package_flags = r.u32()
        self._p_counts = r.p
        (self.name_count, self.name_offset, self.export_count, self.export_offset,
         self.import_count, self.import_offset, self.depends_offset,
         self.ie_guids_offset, self.import_guids_count, self.export_guids_count,
         self.thumbnail_offset) = [r.i32() for _ in range(11)]
        self.guid = r.raw(16)
        self._p_gens = r.p + 4
        self.generations = [(r.i32(), r.i32(), r.i32()) for _ in range(r.i32())]
        self.engine_version = r.i32()
        self.cooker_version = r.i32()
        self.compression_flags = r.u32()
        self.summary_chunks = [r.raw(16) for _ in range(r.i32())]
        self.unk5 = r.u32()
        self.additional_packages = [r.fstring() for _ in range(r.i32())]
        self.texture_allocs = []
        for _ in range(r.i32()):
            hdr = r.raw(20)
            idx = [r.i32() for _ in range(r.i32())]
            self.texture_allocs.append((hdr, idx))
        self._p_garbage = r.p
        self.garbage_size = r.i32()
        self.chunk_info_offset = r.i32()
        self.last_block_size = r.i32()
        self.summary_end = r.p

        enc_size = (self.total_header_size - self.garbage_size - self.name_offset + 15) & ~15
        self.key = key
        dec = self._aes().decryptor().update(raw[self.name_offset:self.name_offset + enc_size])
        self.decrypted_header = dec

        self.chunk_entry_size = None
        for esize in (36, 24):
            cr = Reader(dec, self.chunk_info_offset)
            chunks = []
            try:
                for _ in range(cr.i32()):
                    uo, us, co, cs = cr.i64(), cr.i32(), cr.i64(), cr.i32()
                    extra = cr.raw(esize - 24)
                    chunks.append([uo, us, co, cs, extra])
            except struct.error:
                continue
            fits = (self.name_offset + self.chunk_info_offset + 4 + esize * len(chunks) + self.garbage_size
                    == self.total_header_size)
            if fits and all(a[0] + a[1] == b[0] for a, b in zip(chunks, chunks[1:])) and all(
                    0 < c[3] and c[2] + c[3] <= len(raw) for c in chunks):
                self.chunks = chunks
                self.chunk_entry_size = esize
                break
        if self.chunk_entry_size is None:
            raise ValueError('unrecognised compressed chunk table layout')

        total = max([c[0] + c[1] for c in self.chunks] + [self.total_header_size])
        buf = bytearray(total)
        buf[:self.name_offset] = raw[:self.name_offset]
        buf[self.name_offset:self.name_offset + len(dec)] = dec[:total - self.name_offset]
        for uo, us, co, cs, _ in self.chunks:
            buf[uo:uo + us] = decompress_chunk(raw[co:co + cs])
        self.data = buf
        self.new_names = []
        self.new_imports = []
        self._parse_tables()

    def _aes(self):
        return Cipher(algorithms.AES(self.key), modes.ECB())

    def _parse_tables(self):
        r = Reader(self.data, self.name_offset)
        self.names = []
        self.name_flags = []
        for _ in range(self.name_count):
            self.names.append(r.fstring())
            self.name_flags.append(r.u64())
        self.name_lookup = {}
        for i, n in enumerate(self.names):
            self.name_lookup.setdefault(n.lower(), i)

        r.p = self.import_offset
        self.imports = []
        for _ in range(self.import_count):
            im = Import()
            im.class_package = self.read_name(r)
            im.class_name = self.read_name(r)
            im.outer = r.i32()
            im.name = self.read_name(r)
            self.imports.append(im)

        r.p = self.export_offset
        self.exports = []
        for i in range(self.export_count):
            e = Export()
            e.table_pos = r.p
            e.index = i + 1
            e.class_index = r.i32()
            e.super_index = r.i32()
            e.outer = r.i32()
            e.name = self.read_name(r)
            e.archetype = r.i32()
            e.flags = r.u64()
            e.serial_size = r.i32()
            e.serial_offset = r.i64()
            e.export_flags = r.u32()
            e.net_counts = [r.i32() for _ in range(r.i32())]
            e.guid = r.raw(16)
            e.package_flags = r.u32()
            self.exports.append(e)

    def read_name(self, r):
        idx, num = r.i32(), r.i32()
        return self.fname(idx, num)

    def fname(self, idx, num=0):
        if not 0 <= idx < len(self.names):
            return f'<badname:{idx}>'
        n = self.names[idx]
        return f'{n}_{num - 1}' if num else n

    def obj(self, ref):
        if ref > 0:
            return self.exports[ref - 1]
        if ref < 0:
            return self.imports[-ref - 1]
        return None

    def obj_name(self, ref):
        o = self.obj(ref)
        return 'None' if o is None else o.name

    def obj_outer(self, ref):
        o = self.obj(ref)
        return 0 if o is None else o.outer

    def obj_class(self, ref):
        if ref > 0:
            c = self.exports[ref - 1].class_index
            return 'Class' if c == 0 else self.obj_name(c)
        if ref < 0:
            return self.imports[-ref - 1].class_name
        return 'None'

    def obj_path(self, ref):
        parts = []
        seen = 0
        while ref and seen < 64:
            parts.append(self.obj_name(ref))
            ref = self.obj_outer(ref)
            seen += 1
        return '.'.join(reversed(parts))

    def export_data(self, e):
        return bytes(self.data[e.serial_offset:e.serial_offset + e.serial_size])

    def find_name(self, s):
        return self.name_lookup.get(s.lower())

    def add_name(self, s):
        i = self.find_name(s)
        if i is not None:
            return i
        flags = collections.Counter(self.name_flags).most_common(1)[0][0]
        self.names.append(s)
        self.name_flags.append(flags)
        self.new_names.append((s, flags))
        i = len(self.names) - 1
        self.name_lookup[s.lower()] = i
        return i

    def add_import(self, class_package, class_name, outer, name):
        for k, im in enumerate(self.imports):
            if (im.name.lower() == name.lower() and im.outer == outer
                    and im.class_name.lower() == class_name.lower()):
                return -(k + 1)
        im = Import()
        im.class_package = class_package
        im.class_name = class_name
        im.outer = outer
        im.name = name
        for n in (class_package, class_name, name):
            self.add_name(n)
        self.imports.append(im)
        self.new_imports.append(im)
        return -len(self.imports)

    def name_ref(self, s):
        m = re.match(r'^(.*)_(\d+)$', s)
        i = self.find_name(s)
        if i is not None:
            return i, 0
        if m and self.find_name(m.group(1)) is not None and not m.group(2).startswith('0'):
            return self.find_name(m.group(1)), int(m.group(2)) + 1
        return self.add_name(s), 0


def decompress_chunk(blob):
    r = Reader(blob)
    tag, block_size, csize, usize = r.u32(), r.u32(), r.u32(), r.u32()
    if tag != TAG:
        raise ValueError('bad chunk tag')
    blocks = []
    total = 0
    while total < usize:
        c, u = r.u32(), r.u32()
        blocks.append((c, u))
        total += u
    out = bytearray()
    for c, u in blocks:
        out += zlib.decompress(r.raw(c))
    return bytes(out)


def compress_chunk(data, block_size=0x20000, level=9):
    blocks = []
    for off in range(0, len(data), block_size):
        piece = data[off:off + block_size]
        blocks.append((zlib.compress(piece, level), len(piece)))
    body = b''.join(b for b, _ in blocks)
    out = bytearray(struct.pack('<IIII', TAG, block_size, len(body), len(data)))
    for b, u in blocks:
        out += struct.pack('<II', len(b), u)
    return bytes(out + body)


def chunk_block_size(blob):
    return struct.unpack_from('<I', blob, 4)[0]


def _fstring(s):
    b = s.encode('latin-1') + b'\0'
    return struct.pack('<i', len(b)) + b


def save_package(pkg, out_path, replacements):
    """Write pkg with export data replaced (and any names/imports added via add_name/add_import)."""
    first_uo = min(c[0] for c in pkg.chunks)
    hdr = bytearray(pkg.data[:first_uo])
    body = bytearray(pkg.data[first_uo:])
    name_blob = b''.join(_fstring(n) + struct.pack('<Q', f) for n, f in pkg.new_names)
    imp_blob = bytearray()
    for im in pkg.new_imports:
        for nm in (im.class_package, im.class_name):
            imp_blob += struct.pack('<ii', *pkg.name_ref(nm))
        imp_blob += struct.pack('<i', im.outer)
        imp_blob += struct.pack('<ii', *pkg.name_ref(im.name))
    new_exports = getattr(pkg, 'new_exports', [])
    ex_blob = bytearray()
    for ne in new_exports:
        ex_blob += struct.pack('<iii', ne['class_index'], ne['super_index'], ne['outer'])
        ex_blob += struct.pack('<ii', *pkg.name_ref(ne['name']))
        ex_blob += struct.pack('<i', ne['archetype'])
        ex_blob += struct.pack('<Q', ne['flags'])
        ex_blob += struct.pack('<iq', 0, 0)
        ex_blob += struct.pack('<I', ne['export_flags'])
        ex_blob += struct.pack('<i', 0) + b'\0' * 16
        ex_blob += struct.pack('<I', ne['package_flags'])
    dn, di, dx = len(name_blob), len(imp_blob), len(ex_blob)
    delta = dn + di
    total = delta + dx
    if total:
        hdr = (hdr[:pkg.import_offset] + name_blob + hdr[pkg.import_offset:pkg.export_offset] + imp_blob
               + hdr[pkg.export_offset:pkg.depends_offset] + ex_blob + hdr[pkg.depends_offset:])
        c = pkg._p_counts
        fields = list(struct.unpack_from('<11i', hdr, c))
        fields[0] += len(pkg.new_names)
        fields[2] += len(new_exports)
        fields[3] += delta
        fields[4] += len(pkg.new_imports)
        fields[5] += dn
        for k in (6, 7):
            fields[k] += total
        if fields[10]:
            fields[10] += total
        struct.pack_into('<11i', hdr, c, *fields)
        g = pkg._p_gens + 12 * (len(pkg.generations) - 1)
        ec, nc, noc = struct.unpack_from('<3i', hdr, g)
        struct.pack_into('<3i', hdr, g, ec + len(new_exports), nc + len(pkg.new_names), noc + getattr(pkg, 'net_object_delta', 0))
    if not total and getattr(pkg, 'net_object_delta', 0):
        g = pkg._p_gens + 12 * (len(pkg.generations) - 1)
        ec, nc, noc = struct.unpack_from('<3i', hdr, g)
        struct.pack_into('<3i', hdr, g, ec, nc, noc + pkg.net_object_delta)
    exp_shift = dn + di
    new_first = first_uo + total
    data = hdr + body
    chunks = [list(c) for c in pkg.chunks]
    for ch in chunks:
        ch[0] += total
    end = max(ch[0] + ch[1] for ch in chunks)
    table = {e.index: (e.table_pos + exp_shift, e.serial_size, e.serial_offset + total) for e in pkg.exports}
    for k in range(len(new_exports)):
        table[len(pkg.exports) + 1 + k] = (pkg.depends_offset + exp_shift + 72 * k, 0, 0)
    for idx, (pos, size, off) in table.items():
        struct.pack_into('<iq', data, pos + 32, size, off)
    dirty = set()
    for idx, blob in replacements.items():
        pos, size, off = table[idx]
        if len(blob) > size:
            off = end
            end += len(blob)
            data += b'\0' * (end - len(data))
            last = max(range(len(chunks)), key=lambda i: chunks[i][0])
            chunks[last][1] = end - chunks[last][0]
        data[off:off + len(blob)] = blob
        struct.pack_into('<iq', data, pos + 32, len(blob), off)
        for i, ch in enumerate(chunks):
            if ch[0] < off + len(blob) and off < ch[0] + ch[1]:
                dirty.add(i)

    es = pkg.chunk_entry_size
    plain_len = (new_first - pkg.name_offset) + 4 + es * len(chunks)
    garbage = pkg.garbage_size
    ths = pkg.name_offset + plain_len + garbage
    order = sorted(range(len(chunks)), key=lambda i: pkg.chunks[i][2])
    comp_off = ths
    blobs = {}
    for i in order:
        uo, us, co, cs, extra = chunks[i]
        orig = pkg.raw[pkg.chunks[i][2]:pkg.chunks[i][2] + pkg.chunks[i][3]]
        if i in dirty or us != pkg.chunks[i][1]:
            blob = compress_chunk(bytes(data[uo:uo + us]), chunk_block_size(orig))
        else:
            blob = orig
        chunks[i][2] = comp_off
        chunks[i][3] = len(blob)
        blobs[i] = blob
        comp_off += len(blob)

    struct.pack_into('<i', data, 8, ths)
    struct.pack_into('<i', data, pkg._p_garbage + 4, new_first - pkg.name_offset)
    plain = bytearray(data[pkg.name_offset:new_first])
    plain += struct.pack('<i', len(chunks))
    for uo, us, co, cs, extra in chunks:
        plain += struct.pack('<qiqi', uo, us, co, cs) + extra
    old_enc = (pkg.total_header_size - pkg.garbage_size - pkg.name_offset + 15) & ~15
    old_plain = (first_uo - pkg.name_offset) + 4 + es * len(pkg.chunks)
    garbage_plain = pkg.decrypted_header[old_plain:old_enc] + pkg.raw[pkg.name_offset + old_enc:pkg.total_header_size]
    enc_len = (len(plain) + 15) & ~15
    pad = enc_len - len(plain)
    plain += garbage_plain[:pad]
    enc = pkg._aes().encryptor().update(bytes(plain))
    out = bytearray(data[:pkg.name_offset])
    out += enc
    out += garbage_plain[pad:pad + garbage - pad]
    if len(out) != ths:
        raise ValueError(f'header size mismatch {len(out)} != {ths}')
    for i in order:
        out += blobs[i]
    with open(out_path, 'wb') as f:
        f.write(out)
    return len(out)
