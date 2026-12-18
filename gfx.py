#!/usr/bin/env python3
"""Read and replace the Scaleform (GFx) movies inside Rocket League packages.

  gfx.py list    PACKAGE                          movies in the package
  gfx.py extract PACKAGE OUTDIR [--name MOVIE]    write movies as .gfx files
  gfx.py replace PACKAGE MOVIE.gfx OUT [--name MOVIE]
                                                  write a copy with one movie swapped

PACKAGE is a .upk file, for example GFx_GarageMenu_SF.upk. --name is only
needed when a package holds more than one movie. Edit an extracted movie with
a Flash tool such as JPEXS Free Flash Decompiler, then put it back with replace.
"""
import argparse
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from upk import Package, save_package  # noqa: E402


def movies(pkg):
    return [e for e in pkg.exports if pkg.obj_class(e.index) == 'SwfMovie']


def pick(pkg, name):
    found = movies(pkg)
    if name:
        found = [e for e in found if e.name.lower() == name.lower()]
    if len(found) != 1:
        names = ', '.join(e.name for e in movies(pkg)) or 'none'
        sys.exit(f'choose one movie with --name (in this package: {names})')
    return found[0]


def raw_data(pkg, export):
    """The export's bytes plus where its RawData array sits: (data, tag, count)."""
    data = bytearray(pkg.export_data(export))
    tag = struct.pack('<ii', *pkg.name_ref('RawData'))
    at = data.find(tag)
    if at < 0 or data.count(tag) != 1:
        sys.exit(f'{export.name}: RawData property not found')
    # name, type, size (i64), element count, bytes
    size = struct.unpack_from('<i', data, at + 16)[0]
    count = struct.unpack_from('<i', data, at + 24)[0]
    if size != count + 4 or at + 28 + count > len(data):
        sys.exit(f'{export.name}: unexpected RawData layout')
    return data, at, count


def movie_bytes(pkg, export):
    data, at, count = raw_data(pkg, export)
    return bytes(data[at + 28:at + 28 + count])


def cmd_list(args):
    pkg = Package(args.package)
    for export in movies(pkg):
        movie = movie_bytes(pkg, export)
        print(f'{export.name}  {len(movie)} bytes  {movie[:3].decode("latin-1")}')


def cmd_extract(args):
    pkg = Package(args.package)
    wanted = [pick(pkg, args.name)] if args.name else movies(pkg)
    os.makedirs(args.outdir, exist_ok=True)
    for export in wanted:
        # Object names come from the package, so keep them to plain file names.
        safe = ''.join(c if c.isalnum() or c in '-_' else '_' for c in export.name)
        path = os.path.join(args.outdir, safe + '.gfx')
        with open(path, 'wb') as fh:
            fh.write(movie_bytes(pkg, export))
        print('wrote', path)


def cmd_replace(args):
    if os.path.abspath(args.out) == os.path.abspath(args.package):
        sys.exit('OUT must be a different file from PACKAGE, so the original is kept')
    pkg = Package(args.package)
    export = pick(pkg, args.name)
    with open(args.movie, 'rb') as fh:
        movie = fh.read()
    if movie[:3] not in (b'GFX', b'CFX', b'FWS', b'CWS'):
        sys.exit(f'{args.movie} is not a Flash or Scaleform movie')
    data, at, count = raw_data(pkg, export)
    data[at + 28:at + 28 + count] = movie
    struct.pack_into('<i', data, at + 16, len(movie) + 4)
    struct.pack_into('<i', data, at + 24, len(movie))
    save_package(pkg, args.out, {export.index: bytes(data)})
    if movie_bytes(Package(args.out), pick(Package(args.out), args.name)) != movie:
        sys.exit('the written package does not read back correctly')
    print(f'wrote {args.out}: {export.name} {count} -> {len(movie)} bytes')


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest='command', required=True)
    p = sub.add_parser('list')
    p.add_argument('package')
    p.set_defaults(run=cmd_list)
    p = sub.add_parser('extract')
    p.add_argument('package')
    p.add_argument('outdir')
    p.add_argument('--name')
    p.set_defaults(run=cmd_extract)
    p = sub.add_parser('replace')
    p.add_argument('package')
    p.add_argument('movie')
    p.add_argument('out')
    p.add_argument('--name')
    p.set_defaults(run=cmd_replace)
    args = parser.parse_args()
    args.run(args)


if __name__ == '__main__':
    main()
