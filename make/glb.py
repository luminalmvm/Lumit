"""Small models as .glb, for scenes built in Lumit. y is up and z comes towards the camera, in metres.
    s = Glb(); m = s.material('Brick', base='brick.jpg', normal='n.jpg', arm='arm.jpg', tile=2); s.add('Wall', plane(8, 4.5, 2), m); s.save('wall.glb')"""
import json, math, struct, numpy as np
A = lambda x, t=np.float32: np.asarray(x, t)
def norm(v): return v / np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1e-9)
def grid(P, uv, closed_u=False):
    """Triangles over a (rows, cols, 3) sheet of points, with smooth normals."""
    r, c = P.shape[:2]; i = np.arange(r*c).reshape(r, c)
    a, b, d, e = i[:-1, :-1], i[:-1, 1:], i[1:, :-1], i[1:, 1:]
    F = np.concatenate([np.stack([a, d, b], -1).reshape(-1, 3), np.stack([b, d, e], -1).reshape(-1, 3)])
    V = P.reshape(-1, 3); N = np.zeros_like(V); fn = np.cross(V[F[:, 1]] - V[F[:, 0]], V[F[:, 2]] - V[F[:, 0]])
    for k in range(3): np.add.at(N, F[:, k], fn)
    if closed_u:
        N = N.reshape(r, c, 3); s = N[:, 0] + N[:, -1]; N[:, 0] = N[:, -1] = s; N = N.reshape(-1, 3)
    return A(V), A(norm(N)), A(uv.reshape(-1, 2)), F.astype(np.uint32)
def plane(w, h, tile=None, n=1):
    """A wall facing the camera. tile is how many metres one picture covers."""
    x, y = np.meshgrid(np.linspace(-w/2, w/2, n+1), np.linspace(h/2, -h/2, n+1)); P = np.stack([x, y, 0*x], -1)
    return grid(P, np.stack([(x + w/2) / (tile or w), (h/2 - y) / (tile or h)], -1))
def heights(H, w, d, tile=1.0):
    """Ground from an array of heights in metres, w across and d deep, its first row farthest away."""
    r, c = H.shape; x, z = np.meshgrid(np.linspace(-w/2, w/2, c), np.linspace(-d/2, d/2, r))
    return grid(np.stack([x, H, z], -1), np.stack([x / tile, z / tile], -1))
def lathe(prof, n=96, tile=(1, 1)):
    """Turn (radius, z) points about the z axis, so a dial faces the camera. Go from the front of the middle outwards, then back. Repeat a point for a hard edge."""
    p = A(prof, float); a = np.linspace(0, 2*math.pi, n+1); r = p[:, 0][:, None]; z = p[:, 1][:, None]
    P = np.stack([r*np.cos(a), r*np.sin(a), z + 0*a], -1); s = np.r_[0, np.cumsum(np.hypot(*np.diff(p, axis=0).T))]
    uv = np.stack(np.broadcast_arrays(a / (2*math.pi) * tile[0], s[:, None] * tile[1]), -1); return grid(P, uv, True)
def tube(path, r, n=20, closed=False, caps=True):
    """A round tube along (x, y, z) points. Round ends unless closed."""
    p = A(path, float); m = len(p)
    if closed: p = np.vstack([p, p[:1]]); m += 1
    t = norm(np.gradient(p, axis=0));
    if closed: t[0] = t[-1] = norm(p[1] - p[-2])
    u = np.cross(t[0], [0, 0, 1.]); u = u if np.linalg.norm(u) > .1 else np.cross(t[0], [0, 1., 0]); U = [norm(u)]
    for k in range(1, m): q = U[-1] - t[k] * np.dot(U[-1], t[k]); U.append(norm(q))
    U = A(U, float); W = np.cross(t, U); a = np.linspace(0, 2*math.pi, n+1); C, R, T2, UU, WW = p, np.full(m, r), t, U, W
    if caps and not closed:
        e = np.linspace(0, math.pi/2, 7)[:-1]
        C = np.vstack([p[0] - t[0]*(r*np.cos(e))[:, None], p, p[-1] + t[-1]*(r*np.sin(e[1:]))[:, None], p[-1] + t[-1]*r]); R = np.r_[r*np.sin(e), R, r*np.cos(e[1:]), 0]
        UU = np.vstack([np.repeat(U[:1], 6, 0), U, np.repeat(U[-1:], 6, 0)]); WW = np.vstack([np.repeat(W[:1], 6, 0), W, np.repeat(W[-1:], 6, 0)])
    P = C[:, None] + R[:, None, None] * (UU[:, None] * np.cos(a)[None, :, None] + WW[:, None] * np.sin(a)[None, :, None])
    s = np.r_[0, np.cumsum(np.linalg.norm(np.diff(C, axis=0), axis=1))]
    return grid(P[:, ::-1], np.stack(np.broadcast_arrays(a[::-1] / (2*math.pi), s[:, None]), -1), True)
def box(w, h, d, bevel=0.0, seg=3, tile=1.0):
    """A block about its middle, with its edges rounded by bevel."""
    parts = []; n = seg * 2 + 2 if bevel else 2
    for ax in range(3):
        for sg in (1, -1):
            o = [w, h, d]; i, j = [(1, 2), (2, 0), (0, 1)][ax]; b = min(bevel, min(o) / 2)
            def line(L):
                if not b: return np.array([-L/2, L/2])
                e = np.linspace(0, math.pi/4, seg+1); q = L/2 - b + b*np.tan(e)*1.0; return np.r_[-q[::-1], q]
            U, V = np.meshgrid(line(o[i]), line(o[j])); P = np.zeros(U.shape + (3,)); P[..., i] = U; P[..., j] = V; P[..., ax] = sg * o[ax] / 2
            if b:
                core = np.clip(P, -(A(o, float)/2 - b), A(o, float)/2 - b); dv = P - core; P = core + norm(dv) * b
            if sg > 0: P = P[:, ::-1]; U = U[:, ::-1]; V = V[:, ::-1]
            g = grid(P, np.stack([U / tile, V / tile], -1))
            if b:
                core = np.clip(g[0], -(A(o)/2 - b), A(o)/2 - b); g = (g[0], A(norm(g[0] - core)), g[2], g[3])
            parts.append(g)
    return join(*parts)
def sphere(r, n=48):
    e = np.linspace(math.pi/2, -math.pi/2, n//2 + 1); return lathe([(r*math.cos(q), r*math.sin(q)) for q in e], n)
def join(*ms):
    o = 0; F = []
    for m in ms: F.append(m[3] + o); o += len(m[0])
    return tuple(np.concatenate([m[k] for m in ms]) for k in range(3)) + (np.concatenate(F),)
def move(m, x=0, y=0, z=0, turn=(0, 0, 0), size=1.0):
    """Turn about x, then y, then z in degrees, then size, then move."""
    R = np.eye(3)
    for k, d in enumerate(turn):
        a = math.radians(d); c, s = math.cos(a), math.sin(a); q = np.eye(3); i, j = [(1, 2), (2, 0), (0, 1)][k]; q[i, i] = q[j, j] = c; q[i, j] = -s; q[j, i] = s; R = q @ R
    return A((m[0] * A(size)) @ R.T + [x, y, z]), A(m[1] @ R.T), m[2], m[3]
class Glb:
    def __init__(s): s.bin = bytearray(); s.j = {'asset': {'version': '2.0'}, 'scene': 0, 'scenes': [{'nodes': []}], 'nodes': [], 'meshes': [], 'materials': [], 'accessors': [], 'bufferViews': [], 'textures': [], 'images': [], 'samplers': [{'wrapS': 10497, 'wrapT': 10497, 'magFilter': 9729, 'minFilter': 9987}], 'extensionsUsed': []}; s.pics = {}
    def _view(s, b, **k): 
        while len(s.bin) % 4: s.bin.append(0)
        s.j['bufferViews'].append({'buffer': 0, 'byteOffset': len(s.bin), 'byteLength': len(b), **k}); s.bin += b; return len(s.j['bufferViews']) - 1
    def _acc(s, a, kind, tgt):
        c = {np.dtype('float32'): 5126, np.dtype('uint32'): 5125}[a.dtype]; d = {'bufferView': s._view(a.tobytes(), target=tgt), 'componentType': c, 'count': len(a) if kind != 'SCALAR' else a.size, 'type': kind}
        if kind == 'VEC3': d.update(min=[float(q) for q in a.min(0)], max=[float(q) for q in a.max(0)])
        s.j['accessors'].append(d); return len(s.j['accessors']) - 1
    def pic(s, path):
        if path not in s.pics:
            s.j['images'].append({'bufferView': s._view(open(path, 'rb').read()), 'mimeType': 'image/png' if path.endswith('png') else 'image/jpeg'}); s.j['textures'].append({'sampler': 0, 'source': len(s.j['images']) - 1}); s.pics[path] = {'index': len(s.j['textures']) - 1}
        return dict(s.pics[path])
    def material(s, name, colour=(1, 1, 1), metal=0.0, rough=.6, glow=None, power=1.0, base=None, normal=None, arm=None, glowing=None, bump=1.0, through=0.0, ior=1.5, coat=0.0, coat_rough=.05, alpha=1.0, both=True):
        """colour and glow are linear light. arm is Poly Haven's occlusion, roughness and metal picture."""
        p = {'baseColorFactor': [*map(float, colour), float(alpha)], 'metallicFactor': float(metal), 'roughnessFactor': float(rough)}; m = {'name': name, 'pbrMetallicRoughness': p, 'doubleSided': both}; x = {}
        if base: p['baseColorTexture'] = s.pic(base)
        if arm: p['metallicRoughnessTexture'] = s.pic(arm); m['occlusionTexture'] = s.pic(arm)
        if normal: m['normalTexture'] = {**s.pic(normal), 'scale': float(bump)}
        if glow: m['emissiveFactor'] = [*map(float, glow)]; x['KHR_materials_emissive_strength'] = {'emissiveStrength': float(power)}
        if glowing: m['emissiveTexture'] = s.pic(glowing); m.setdefault('emissiveFactor', [1., 1., 1.])
        if through: x['KHR_materials_transmission'] = {'transmissionFactor': float(through)}; x['KHR_materials_ior'] = {'ior': float(ior)}
        if coat: x['KHR_materials_clearcoat'] = {'clearcoatFactor': float(coat), 'clearcoatRoughnessFactor': float(coat_rough)}
        if alpha < 1: m['alphaMode'] = 'BLEND'
        if x: m['extensions'] = x; s.j['extensionsUsed'] = sorted(set(s.j['extensionsUsed']) | set(x))
        s.j['materials'].append(m); return len(s.j['materials']) - 1
    def add(s, name, mesh, mat):
        V, N, T, F = mesh; pr = {'attributes': {'POSITION': s._acc(A(V), 'VEC3', 34962), 'NORMAL': s._acc(A(N), 'VEC3', 34962), 'TEXCOORD_0': s._acc(A(T), 'VEC2', 34962)}, 'indices': s._acc(F.reshape(-1).astype(np.uint32), 'SCALAR', 34963), 'material': mat}
        s.j['meshes'].append({'name': name, 'primitives': [pr]}); s.j['nodes'].append({'name': name, 'mesh': len(s.j['meshes']) - 1}); s.j['scenes'][0]['nodes'].append(len(s.j['nodes']) - 1)
    def save(s, path):
        j = {k: v for k, v in s.j.items() if v != []}; j['buffers'] = [{'byteLength': len(s.bin)}]; t = json.dumps(j).encode(); t += b' ' * (-len(t) % 4); b = bytes(s.bin) + b'\0' * (-len(s.bin) % 4)
        open(path, 'wb').write(struct.pack('<III', 0x46546C67, 2, 28 + len(t) + len(b)) + struct.pack('<II', len(t), 0x4E4F534A) + t + struct.pack('<II', len(b), 0x4E4942) + b); print(path, len(b) // 1024, 'KB')
if __name__ == '__main__':
    for n, m in {'plane': plane(2, 1), 'box': box(1, 1, 1, .1), 'ball': sphere(1), 'tube': tube([(0, 0, 0), (1, 0, 0), (1, 1, 0)], .1)}.items():
        V, N, T, F = m; c = V.mean(0) if n != 'plane' else A([0, 0, -1]); f = V[F]; g = np.cross(f[:, 1] - f[:, 0], f[:, 2] - f[:, 0]); big = np.linalg.norm(g, axis=1) > 1e-9
        assert (np.einsum('ij,ij->i', g, N[F[:, 0]])[big] > -1e-6).mean() > .98, n + ' normals'
        if n in ('box', 'ball', 'plane'): assert (np.einsum('ij,ij->i', g, f.mean(1) - c)[big] > 0).all(), n + ' faces in'
    print('meshes face out')
