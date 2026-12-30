"""Small pieces for writing .lum projects by hand, taken from Stack's builder."""
import copy, json, math, os, uuid, zipfile
P = os.path.expanduser('~/Desktop/Lumit/.work/projects/w/stack/now.lum')
Z = zipfile.ZipFile(P); BASE = json.loads(Z.read('project.json'))
SRC = {l['name']: l for l in BASE['items'][0]['Composition']['layers']}
INK, CREAM = [0.0033465358, 0.0036765074, 0.004391442, 1.0], [0.8879, 0.8632, 0.7913, 1.0]
INDIGO, MINT, AMBER, CORAL = ([0.13286832, 0.17144111, 0.7912979, 1.0], [0.061246052, 0.58407843, 0.2704978, 1.0],
                             [0.7454042, 0.3662526, 0.045186203, 1.0], [0.7454042, 0.16202937, 0.06847817, 1.0])
NS = uuid.UUID('6f1c8a50-1d2e-4c8f-9f51-0a7c5b1e9d10')
FPS = 60
uid = lambda s: str(uuid.uuid5(NS, s))
def side(s):
    if s == 'L': return 'Linear'
    if s == 'H': return 'Hold'
    sp, inf = s if isinstance(s, tuple) else (0.0, s)
    return {'Bezier': {'speed': float(sp), 'influence': float(inf)}}
T = lambda f: [int(round(f * 10)), FPS * 10] if f != int(f) else [int(f), FPS]
S = lambda v: {'animation': {'Static': float(v)}}
X = lambda s, v=0.0: {'animation': {'Expression': s}, 'expr': {'language': 'javascript', 'value': [float(v)]}}
def K(*keys):
    """(frame, value[, in, out]) with an ease of 0.33 where none is given."""
    r = []
    for k in keys:
        f, v, i, o = (list(k) + [.33, .33])[:4] if len(k) == 2 else k if len(k) == 4 else (*k, k[2])
        r.append({'time': T(f), 'value': float(v), 'interp_in': side(i), 'interp_out': side(o)})
    return {'animation': {'Keyframed': r}}
def rect(x, y, w, h, r):
    k = r * 0.5523
    p = lambda a, b, i=(0, 0), o=(0, 0): {'pos': [float(a), float(b)], 'tan_in': [float(i[0]), float(i[1])], 'tan_out': [float(o[0]), float(o[1])]}
    return {'vertices': [p(x+r, y, (-k, 0)), p(x+w-r, y, o=(k, 0)), p(x+w, y+r, (0, -k)), p(x+w, y+h-r, o=(0, k)),
                         p(x+w-r, y+h, (k, 0)), p(x+r, y+h, o=(-k, 0)), p(x, y+h-r, (0, k)), p(x, y+r, o=(0, -k))], 'closed': True}
def mix(a, b, u): return [p + (q - p) * u for p, q in zip(a, b)]
def ramp(u, stops=(INDIGO, MINT, AMBER, CORAL)):
    u = max(0, min(1, u)) * (len(stops) - 1); i = min(int(u), len(stops) - 2); return mix(stops[i], stops[i+1], u - i)
def layer(name, kind, start=0, end=None, label=7, **tr):
    l = copy.deepcopy(SRC['Stack']); l.update(id=uid(name), name=name, kind=kind, label=label, parent=None, in_point=T(start), out_point=T(end))
    t = l['transform']
    for a in ('anchor_x', 'anchor_y', 'position_x', 'position_y'): t[a] = S(0)
    t['scale_x'] = t['scale_y'] = S(100)
    for a, v in tr.items(): t[a] = v if isinstance(v, dict) else S(v)
    return l
def words(name, text, size, start, end, face='Black', family='Montserrat', fill=INK, tracking=0.0, label=3, says=None, align=None, x=0, y=0, **tr):
    """x and y are the left end of the baseline: the box starts ceil(.15 size) in, and the first baseline sits .968 down."""
    pad = math.ceil(.15 * size); rise = {'Montserrat': .968, 'IBM Plex Mono': 1.025, 'Hanken Grotesk': 1.0, 'Georgia': .917, 'Inter': .969}[family]
    doc = {'text': text, 'size': float(size), 'fill': fill, 'style': {'family': family, 'face': face, 'kerning': 'Metrics', 'tracking': float(tracking)}}
    if says: doc.update(expression=says, expr={'language': 'javascript'})
    l = layer(name, {'Text': {'document': doc}}, start, end, label, anchor_x=pad, anchor_y=pad + rise * size, position_x=x, position_y=y, **tr)
    return l
def slab(name, w, h, r, fill, start, end, label=7, lit=True, **tr):
    c = [{'id': uid(name+'f'), 'name': 'Slab', 'path': rect(0, 0, w, h, r), 'fill': fill, 'stroke': None, 'stroke_width': 0.0, 'opacity': 100.0}]
    if lit: c.insert(1, {'id': uid(name+'e'), 'name': 'Lit edge', 'path': rect(0, 0, w, h, r), 'fill': None, 'stroke': [min(1, q * .35 + .62) for q in fill[:3]] + [1.0], 'stroke_width': 2.0, 'opacity': 50.0})
    return layer(name, {'Shape': {'contents': c}}, start, end, label, **tr)
def slider(name, value):
    return {'id': uid('fx'+name), 'effect': {'namespace': 'Builtin', 'match_name': 'slider_control', 'version': 1}, 'enabled': True, 'custom_name': name,
            'params': [{'id': 'slider', 'value': {'Float': value}}], 'sample_temporally': True}
def grain(end): l = copy.deepcopy(SRC['Grain']); l.update(id=uid('Grain'), out_point=T(end)); return l
def room(end, **kw):
    l = copy.deepcopy(SRC['Room']); l.update(id=uid('Room'), out_point=T(end)); l['kind']['Shape']['contents'][0].update(kw); return l
def comp(name, layers, frames, w=1920, h=1080, blur=False):
    c = copy.deepcopy({k: v for k, v in BASE['items'][0]['Composition'].items() if k not in ('layers', 'lighting')})
    c.update(id=uid('comp'+name), name=name, width=w, height=h, frame_rate={'num': FPS, 'den': 1}, duration=T(frames), layers=layers)
    c['motion_blur']['enabled'] = blur
    return c
def write(path, comps, folders=()):
    doc = {k: copy.deepcopy(v) for k, v in BASE.items() if k != 'items'}; doc['id'] = uid(os.path.basename(path)); doc['items'] = [{'Composition': c} for c in comps]
    if os.path.exists(path): os.remove(path)
    with zipfile.ZipFile(path, 'w', zipfile.ZIP_DEFLATED) as z:
        z.writestr('manifest.json', Z.read('manifest.json')); z.writestr('project.json', json.dumps(doc, ensure_ascii=False, separators=(',', ':')))
    print(path, sum(len(c['layers']) for c in comps), 'layers')
def v(x, y, i=(0, 0), o=(0, 0)): return {'pos': [float(x), float(y)], 'tan_in': [float(i[0]), float(i[1])], 'tan_out': [float(o[0]), float(o[1])]}
def poly(*pts, closed=True): return {'vertices': [v(*p) for p in pts], 'closed': closed}
def lin(h, a=1.0):
    """A colour as people write it, in the linear light the engine keeps."""
    f = lambda c: c / 12.92 if c <= .04045 else ((c + .055) / 1.055) ** 2.4
    return [f(int(h[i:i+2], 16) / 255) for i in (0, 2, 4)] + [a]
def piece(name, path, fill=None, stroke=None, width=0.0, grad=None, opacity=100.0):
    """grad is (second colour, x0, y0, x1, y1), or six with a kind of its own."""
    c = {'id': uid(name+'p'), 'name': name, 'path': path, 'fill': fill, 'stroke': stroke, 'stroke_width': float(width), 'opacity': float(opacity)}
    if grad: c.update(gradient=grad[5] if len(grad) > 5 else 1, gradient_colour=grad[0], gradient_start_x=float(grad[1]), gradient_start_y=float(grad[2]), gradient_end_x=float(grad[3]), gradient_end_y=float(grad[4]))
    return c
def low(path):
    """The top left of a path. A Shape layer's own space starts there, whatever the numbers in it."""
    vs, xs, ys = path['vertices'], [], []
    for a, b in zip(vs, vs[1:] + vs[:1]):
        p = [a['pos'], [a['pos'][k] + a['tan_out'][k] for k in (0, 1)], [b['pos'][k] + b['tan_in'][k] for k in (0, 1)], b['pos']]
        for i in range(21):
            u = i / 20; w = ((1-u)**3, 3*u*(1-u)**2, 3*u*u*(1-u), u**3)
            xs.append(sum(q*c[0] for q, c in zip(w, p))); ys.append(sum(q*c[1] for q, c in zip(w, p)))
    return min(xs), min(ys)
def shapes(name, pieces, start, end, label=7, **tr):
    """Pieces drawn where they're written, turning and growing about nought."""
    lows = [low(p['path']) for p in pieces]
    tr.setdefault('anchor_x', -min(l[0] for l in lows)); tr.setdefault('anchor_y', -min(l[1] for l in lows))
    return layer(name, {'Shape': {'contents': pieces}}, start, end, label, **tr)
def fx(kind, name, **given):
    """An effect as Lumit writes it, with these values."""
    import glob
    e = next(copy.deepcopy(e) for p in glob.glob(os.path.expanduser('~/Desktop/Lumit/.work/projects/w/*/now.lum')) for i in json.loads(zipfile.ZipFile(p).read('project.json'))['items']
             if 'Composition' in i for l in i['Composition']['layers'] for e in l.get('effects', []) if e['effect']['match_name'] == kind)
    e.update(id=uid('fx' + name), custom_name=None); e.pop('nodes', None)
    for p in e['params']:
        if p['id'] in given:
            q = given.pop(p['id'])
            p['value'] = {'Colour': [S(c) for c in q]} if isinstance(q, list) else {'Float': S(q)}
        elif 'Float' in p['value'] or 'Colour' in p['value']:
            for w in (p['value'].get('Colour') or [p['value']['Float']]):
                if 'Keyframed' in w['animation']: w['animation'] = {'Static': w['animation']['Keyframed'][0]['value']}
    assert not given, given
    return e
