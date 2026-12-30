"""A short way to build a comp through the engine. Lengths in comp pixels, y down, z away from the viewer, as in Lumit.
    s = Scene('Neon', 1920, 1080, 60, 360); s.model('wall.glb', units=200); s.light('Red', 'point', (960, 540, -40), lin('ff2010'), 180, radius=60, fall=900)
    s.fx('Lens', 'glow', threshold=.4); s.save('x.lum'); s.frame(150, 'x.png', .5); s.close()"""
import contextlib, fcntl, json, os, shutil, sys, time
H = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [H, os.path.expanduser('~/Desktop/Lumit/.work/projects')]
from r import Lumit
from kit import lin
@contextlib.contextmanager
def turn():
    """One render at a time for these films, and room for the website's renders, which share their own lock."""
    with open(H + '/../render.lock', 'w') as f, open(os.path.expanduser('~/Desktop/Lumit/.work/projects/render.lock')) as g: fcntl.flock(f, fcntl.LOCK_EX); fcntl.flock(g, fcntl.LOCK_SH); yield
def val(v): return v if isinstance(v, dict) else {'animation': {'Static': float(v)}}
class Scene:
    def __init__(s, name, w=1920, h=1080, fps=60, frames=360, project=None, bg=(0, 0, 0, 1)):
        s.tmp = f'{H}/../tmp/start-{os.getpid()}.lum'; shutil.copy(project or H + '/Studio B.lum', s.tmp); s.L = Lumit(s.tmp)
        s.comp(name, w, h, fps, frames, bg)
    def items(s): r = s.L('item_list'); return r.get('items', r) if isinstance(r, dict) else r
    def comp(s, name, w=1920, h=1080, fps=60, frames=360, bg=(0, 0, 0, 1)):
        """Make a comp and work in it. s.c is its id: set it back to go on with another."""
        s.c = s.L('comp_new', name=name, width=w, height=h, frame_rate=fps, duration=frames, background=list(bg))['id']; s.size = (w, h); return s.c
    def add(s, kind, name, fields=None, **k): return s.L('layer_add', comp=s.c, kind=kind, name=name, index=k.pop('index', 0), **({'fields': fields} if fields else {}), **k)['id']
    def write(s, layer, **f): return s.L('layer_write', comp=s.c, layer=layer, fields=f)
    def put(s, layer, **t):
        """Transform values by their .lum names, a number or kit's K(...)."""
        return s.write(layer, transform={k: val(v) for k, v in t.items()})
    def footage(s, path, name=None, **k):
        s.L('footage_import', paths=[os.path.abspath(path)]); return s.add('footage', name or os.path.splitext(os.path.basename(path))[0], item=os.path.basename(path), **k)
    def model(s, path, name=None, units=200, at=None, shadow='on', **k):
        """The lights Lumit gives a first model are taken away again."""
        was = {l['id'] for l in s.L('comp_get', comp=s.c)['layers']}; i = s.footage(path, name, **k)
        for l in s.L('comp_get', comp=s.c)['layers']:
            if l['id'] not in was and l['id'] != i: s.L('layer_delete', comp=s.c, layer=l['id'])
        x, y, z = at or (s.size[0]/2, s.size[1]/2, 0)
        s.write(i, kind={'Model': {'settings': {'fit': False, 'units': float(units)}}}, transform={'position_x': val(x), 'position_y': val(y), 'position_z': val(z), 'material': {'casts_shadows': shadow}}); return i
    def light(s, name, kind, at, colour=(1, 1, 1), power=100, aim=None, fall=None, radius=50, size=None, cone=None, feather=50, shadow=None, **more):
        """kind: point, spot, area, parallel, ambient. fall in pixels gives an inverse square falloff from radius. shadow is (darkness, diffusion). more: any other field of the light."""
        g = {'kind': kind, 'colour': [val(c) for c in colour[:3]], 'intensity_pct': val(power), 'two_node': bool(aim), 'radius_px': val(radius)}
        if aim: g['point_of_interest'] = [val(a) for a in aim]
        if fall: g.update(falloff='inverse_square_clamped' if fall is True else 'smooth', falloff_px=val(radius if fall is True else fall))
        if size: g['size'] = [val(size[0]), val(size[1])]
        if cone: g.update(cone_angle=val(cone), cone_feather=val(feather))
        if shadow: g.update(casts_shadows=True, shadow_darkness=val(shadow[0]), shadow_diffusion=val(shadow[1]))
        g.update({k: val(v) if isinstance(v, (int, float)) and not isinstance(v, bool) else v for k, v in more.items()})
        i = s.add('light', name); s.write(i, kind={'Light': {'light': g}}, transform={'position_x': val(at[0]), 'position_y': val(at[1]), 'position_z': val(at[2])}); return i
    def around(s, path, power=100, turn=0, tilt=0, show=False, blur=0):
        """Light from a picture of everything round the scene, kept as a hidden source."""
        p = s.footage(path, 'Surroundings', index=0); i = s.add('light', 'Environment')
        s.write(i, kind={'Light': {'light': {'kind': 'environment', 'intensity_pct': val(power), 'source': p, 'show_in_background': show, 'background_blur': val(blur)}}}, transform={'rotation_y': val(turn), 'rotation_x': val(tilt)}); return i
    def fx(s, layer, effect, preset=None, name=None, **given):
        e = s.L('effect_add', comp=s.c, layer=layer, effect=effect); e = e.get('id') or e.get('effect')
        if preset: s.L('effect_set', comp=s.c, layer=layer, effect=e, preset=preset)
        for k, v in given.items(): s.L('effect_set', comp=s.c, layer=layer, effect=e, param=k, **({'keys': v} if isinstance(v, list) and v and isinstance(v[0], dict) else {'value': v}))
        if name: s.L('effect_set', comp=s.c, layer=layer, effect=e, name=name)
        return e
    def look(s, query): return s.L('effect_catalogue', query=query)
    def frame(s, f, out, scale=1.0, comp=None):
        out = os.path.abspath(out)
        if os.path.exists(out): os.remove(out)
        with turn(): b = time.time(); s.L('comp_frame', comp=comp or s.c, time=f, out=out, scale=scale); return round(time.time() - b, 2)
    def mat(s, layer, material, **rows):
        """Rows of a model's material by the names Lumit shows, with _ for spaces: base_colour, roughness, emission_strength, transmission, ior, coat."""
        for k, v in rows.items(): s.L('model_set', comp=s.c, layer=layer, material=material, param=k, **({'keys': v} if isinstance(v, list) and v and isinstance(v[0], dict) else {'value': v}))
    def film(s, out, comp=None, frames=None):
        """A comp, or frames (first, last) of it, as an H.264 .mp4 at its own size and rate. Holds the render turn throughout."""
        out = os.path.abspath(out); os.path.exists(out) and os.remove(out); last = -1; beat = time.time()
        with turn():
            b = time.time(); j = s.L('export_start', comp=comp or s.c, out=out, spec={}, **({'range': list(frames)} if frames else {}))['job']
            while True:
                r = s.L('export_status', job=j)
                if r['state'] not in ('running', 'queued', 'waiting', 'preparing'): break
                if r['done'] != last: last, beat = r['done'], time.time()
                if time.time() - beat > 90: s.L('export_cancel', job=j); raise RuntimeError(f'export stuck at {last}')
                time.sleep(.2)
        print(r, round(time.time() - b, 1), 's'); return r['state']
    def save(s, path):
        if os.path.exists(path): os.remove(path)
        s.L('project_save', path=os.path.abspath(path))
    def close(s): s.L.close(); os.path.exists(s.tmp) and os.remove(s.tmp)
