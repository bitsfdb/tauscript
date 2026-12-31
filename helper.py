#!/usr/bin/env python3
"""velocityrlHelper: build VelocityRL plugins into game packages.

  helper.py build --game COOKED --plugins DIR --out DIR [--enable a,b]

Each plugin is a folder DIR/<id> holding plugin.json:

  {"id": "my-plugin", "name": "My plugin", "version": "1.0.0",
   "main": "main.tas", "ui": "ui/main.js",
   "movies": [{"package": "GFx_GarageMenu_SF.upk", "movie": "GarageMenu", "file": "gfx/menu.gfx"}],
   "dependencies": {"other-plugin": ">=1.0.0"}}

Only "id" and "version" are required. The game folder is never written: changed
packages go to --out and the result is printed as one line of JSON.
"""
import argparse
import json
import os
import re
import shutil
import struct
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from model import World  # noqa: E402
from patcher import OperatorTable, compile_source, split_units  # noqa: E402
from upk import Package, save_package  # noqa: E402
import gfx  # noqa: E402
import newfn  # noqa: E402

ID = re.compile(r'[a-z0-9][a-z0-9_-]{0,63}$')
PACKAGE = re.compile(r'[A-Za-z0-9_]+\.upk$')


class PluginError(Exception):
    def __init__(self, plugin, message):
        super().__init__(message)
        self.plugin = plugin


def inside(plugin, folder, relative):
    """A file of the plugin. Paths that leave its folder are refused."""
    root = os.path.realpath(folder)
    path = os.path.realpath(os.path.join(root, str(relative)))
    if not path.startswith(root + os.sep) or not os.path.isfile(path):
        raise PluginError(plugin, f'{relative}: no such file in the plugin folder')
    return path


def version(text):
    if not re.match(r'\d+(\.\d+){0,2}$', str(text)):
        raise ValueError(f'"{text}" is not a version like 1.2.0')
    parts = [int(p) for p in str(text).split('.')]
    return tuple(parts + [0] * (3 - len(parts)))


def satisfies(have, wanted):
    wanted = str(wanted).strip()
    if wanted in ('', '*'):
        return True
    if wanted.startswith('>='):
        return version(have) >= version(wanted[2:].strip())
    return version(have) == version(wanted)


def read_plugin(folder):
    name = os.path.basename(folder)
    try:
        with open(os.path.join(folder, 'plugin.json'), encoding='utf-8-sig') as fh:
            info = json.load(fh)
        if info.get('id') != name or not ID.match(name):
            raise ValueError('"id" must match the folder name: a-z, 0-9, - and _')
        version(info.get('version'))
        if not isinstance(info.get('dependencies', {}), dict):
            raise ValueError('"dependencies" must be an object')
    except (OSError, ValueError, AttributeError) as error:
        raise PluginError(name, f'plugin.json: {error}')
    info['folder'] = folder
    return info


def order(plugins, enabled):
    """The enabled plugins and what they need, dependencies first."""
    done, path, result = set(), [], []

    def visit(name, needed_by=None):
        if name in done:
            return
        if name not in plugins:
            raise PluginError(needed_by or name, f'{name} is not installed')
        if name in path:
            raise PluginError(name, 'circular dependency: ' + ' -> '.join(path + [name]))
        path.append(name)
        for other, wanted in plugins[name].get('dependencies', {}).items():
            visit(other, name)
            try:
                fits = satisfies(plugins[other]['version'], wanted)
            except ValueError as error:
                raise PluginError(name, str(error))
            if not fits:
                raise PluginError(name, f'needs {other} {wanted}, installed is {plugins[other]["version"]}')
        path.pop()
        done.add(name)
        result.append(plugins[name])

    for name in enabled:
        visit(name)
    return result


def compile_code(game, plugins, out):
    """Compile every main.tas. Returns the names of the packages written."""
    with_code = [p for p in plugins if p.get('main')]
    if not with_code:
        return []
    sources = {}
    for plugin in with_code:
        name = plugin['id']
        with open(inside(name, plugin['folder'], plugin['main']), encoding='utf-8-sig') as fh:
            sources[name] = fh.read()
    with tempfile.TemporaryDirectory() as scratch:
        try:
            replaced, added = newfn.prepare(game, list(sources.values()), scratch)
        except Exception as error:
            owner = next((n for n, s in sources.items() if newfn.new_units(s)), None)
            raise PluginError(owner, str(error) or type(error).__name__)
        return compile_into(World(game, replaced=replaced), with_code, sources, added, out)


def compile_into(world, with_code, sources, added, out):
    table = OperatorTable(world)
    merged, owner = {}, {}
    for plugin in with_code:
        name = plugin['id']
        try:
            source = sources[name]
            for unit in split_units(source):
                key = unit[1].lower()
                if key in owner:
                    raise PluginError(name, f'{unit[1]} is already changed by {owner[key]}')
                owner[key] = name
            for package, changed in compile_source(world, source, table, added).items():
                merged.setdefault(package, {}).update(changed)
        except PluginError:
            raise
        except Exception as error:
            raise PluginError(name, str(error) or type(error).__name__)
    written = []
    for package, changed in merged.items():
        if changed:
            loaded = world.pkgs[package]
            file = os.path.basename(loaded.path)
            save_package(loaded, os.path.join(out, file), changed)
            written.append(file)
    return written


def replace_movies(game, plugins, out, written):
    owner = {}
    for plugin in plugins:
        name = plugin['id']
        for entry in plugin.get('movies', []):
            try:
                file, movie_name = entry['package'], entry['movie']
                if not PACKAGE.match(file) or not os.path.isfile(os.path.join(game, file)):
                    raise PluginError(name, f'{file}: not a game package')
                key = (file.lower(), movie_name.lower())
                if key in owner:
                    raise PluginError(name, f'{movie_name} is already replaced by {owner[key]}')
                owner[key] = name
                with open(inside(name, plugin['folder'], entry['file']), 'rb') as fh:
                    movie = fh.read()
                if movie[:3] not in (b'GFX', b'CFX', b'FWS', b'CWS'):
                    raise PluginError(name, f'{entry["file"]}: not a Flash or Scaleform movie')
                target = os.path.join(out, file)
                package = Package(target if file in written else os.path.join(game, file))
                export = gfx.pick(package, movie_name)
                data, at, count = gfx.raw_data(package, export)
                data[at + 28:at + 28 + count] = movie
                struct.pack_into('<i', data, at + 16, len(movie) + 4)
                struct.pack_into('<i', data, at + 24, len(movie))
                save_package(package, target + '.part', {export.index: bytes(data)})
                os.replace(target + '.part', target)
                if file not in written:
                    written.append(file)
            except PluginError:
                raise
            except (Exception, SystemExit) as error:
                raise PluginError(name, str(error) or type(error).__name__)


def build(game, folder, out, enabled=None):
    game, out = os.path.realpath(game), os.path.realpath(out)
    if out == game or out.startswith(game + os.sep):
        raise PluginError(None, '--out must be outside the game folder')
    names = [n for n in sorted(os.listdir(folder)) if os.path.isfile(os.path.join(folder, n, 'plugin.json'))]
    plugins = {}
    for name in names:
        if enabled is None or name in enabled:
            plugins[name] = read_plugin(os.path.join(folder, name))
    wanted = list(plugins) if enabled is None else list(enabled)
    # Dependencies are loaded even when not ticked themselves.
    queue = list(plugins.values())
    while queue:
        for other in queue.pop().get('dependencies', {}):
            if other not in plugins and other in names:
                plugins[other] = read_plugin(os.path.join(folder, other))
                queue.append(plugins[other])
    chosen = order(plugins, wanted)
    shutil.rmtree(out, ignore_errors=True)
    os.makedirs(out)
    try:
        written = compile_code(game, chosen, out)
        replace_movies(game, chosen, out, written)
        scripts = [{'id': p['id'], 'file': inside(p['id'], p['folder'], p['ui'])} for p in chosen if p.get('ui')]
    except PluginError:
        shutil.rmtree(out, ignore_errors=True)
        raise
    return {'ok': True, 'order': [p['id'] for p in chosen], 'files': written, 'ui': scripts}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest='command', required=True)
    p = sub.add_parser('build')
    p.add_argument('--game', required=True)
    p.add_argument('--plugins', required=True)
    p.add_argument('--out', required=True)
    p.add_argument('--enable', help='comma separated ids; default: all')
    sub.add_parser('version')
    sub.add_parser('room').add_argument('--game', required=True)
    args = parser.parse_args()
    if args.command == 'version':
        print('velocityrlHelper 1.1.0')
        return
    if args.command == 'room':
        found = {}
        for name in ('TAGame', 'ProjectX', 'Engine'):
            path = os.path.join(args.game, name + '.upk')
            if os.path.isfile(path):
                count, free = newfn.room(Package(path))
                found[name] = {'free': len(free), 'count': count}
        print(json.dumps({'ok': True, 'room': found}))
        return
    try:
        enabled = None if args.enable is None else [n for n in args.enable.split(',') if n]
        result = build(args.game, args.plugins, args.out, enabled)
    except PluginError as error:
        result = {'ok': False, 'plugin': error.plugin, 'error': str(error)}
    except Exception as error:
        result = {'ok': False, 'plugin': None, 'error': str(error) or type(error).__name__}
    print(json.dumps(result))
    sys.exit(0 if result['ok'] else 1)


if __name__ == '__main__':
    main()
