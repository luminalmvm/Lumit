"""What the five clips share: a Scene kept in this folder, a camera on keys, and the lens."""
import base, os, sys, math, json, shutil, subprocess, time
import numpy as np, kit, scene
from scene import *; from glb import *; from kit import K, lin
from PIL import Image
from scipy.ndimage import gaussian_filter, zoom
B=base.C; ME=B+'/media'; LK=B+'/look'; os.makedirs(ME,exist_ok=True); os.makedirs(LK,exist_ok=True)
kit.FPS=30
import contextlib,fcntl
@contextlib.contextmanager
def turn():
    d=base.D+'/.work/'
    with open(d+'launch-ads/film/render.lock','a') as f, open(d+'projects/render.lock','a') as g: fcntl.flock(f,fcntl.LOCK_EX); fcntl.flock(g,fcntl.LOCK_SH); yield
scene.turn=turn
class Shot(Scene):
    def __init__(s,name,w=1920,h=1080,frames=210,fps=30,bg=(0,0,0,1)):
        s.tmp=f'{B}/start-{os.getpid()}-{name}.lum'; kit.write(s.tmp,[]); s.L=Lumit(s.tmp); s.comp(name,w,h,fps,frames,bg); s.fps=fps; s.end=frames; s.name=name
    def key(s,*k,ease=None):
        """(frame, value) pairs, straight unless ease."""
        return K(*[(f,v,ease,ease) if ease else (f,v,'L') for f,v in k])
    def camera(s,mm,eye,aim,focus=None,aperture=0,wide=None):
        """eye and aim are points in comp pixels, or a list of (frame, point)."""
        w,h=s.size; c=s.add('camera','Camera'); run=lambda q,n: s.key(*[(f,p[n]) for f,p in q]) if isinstance(q,list) else val(q[n])
        o={'two_node':True,'point_of_interest':[run(aim,n) for n in range(3)]}
        if focus: o.update(depth_of_field=True,focus_distance=focus if isinstance(focus,dict) else val(focus),aperture=val(aperture))
        s.L('layer_write',comp=s.c,layer=c,fields={'kind':{'Camera':{'zoom':val(w*mm/36),'options':o}},'transform':{f'position_{n}':run(eye,i) for i,n in enumerate('xyz')}}); return c
    def solid(s,name,colour=(0,0,0),blend=None,three=False,w=None,h=None,index=0,**t):
        i=s.L('layer_add',comp=s.c,kind='solid',name=name,colour=list(colour)[:3],index=index,**({'width':w,'height':h} if w else {}))['id']
        if three: s.write(i,switches={'three_d':True})
        if blend: s.L('layer_composite',comp=s.c,layer=i,blend=blend)
        if t: s.put(i,**t)
        return i
    def around(s,path,power=100,turn=0,tilt=0,show=False,blur=0):
        """Light from a picture of everything round the scene. A layer the light reads is never drawn."""
        p=s.footage(path,'Surroundings'); i=s.add('light','Environment'); s.write(i,kind={'Light':{'light':{'kind':'environment','intensity_pct':val(power),'environment':{'source':p,'background':show,'blur':val(blur)}}}},transform={'rotation_y':val(turn),'rotation_x':val(tilt)}); return i
    def project(s,p,eye,aim,mm):
        """Where a point in the comp lands in the picture."""
        e,a,p=(np.array(q,float) for q in (eye,aim,p)); f=(a-e)/np.linalg.norm(a-e); r=np.cross((0,1,0),f); r/=np.linalg.norm(r); d=np.cross(f,r); q=p-e; z=s.size[0]*mm/36/(q@f); return s.size[0]/2+(q@r)*z,s.size[1]/2+(q@d)*z
    def look(s,frames,scale=.5,tag=''):
        for f in frames: print(s.name,f,s.frame(f,f'{LK}/{s.name}{tag}-{f:04}.png',scale),'s',flush=True)
fk=lambda *k: [{'time':int(f),'value':float(v),'interp':'linear'} for f,v in k]      # keys for an effect's control
def fbm(n,oct=7,seed=0,gain=.5,base_=4,ridged=False):
    """n by n noise, 0 to 1."""
    g=np.random.default_rng(seed); out=np.zeros((n,n)); a=1; t=0
    for o in range(oct):
        k=base_*2**o+3; q=zoom(g.random((k,k)),n/(k-3),order=3)[:n,:n] if k-3<n else g.random((n,n))
        if q.shape[0]<n: q=np.pad(q,((0,n-q.shape[0]),(0,n-q.shape[1])),mode='edge')
        if ridged: q=1-abs(2*q-1); q=q*q
        out+=a*q; t+=a; a*=gain
    return out/t
def jpg(name,a): Image.fromarray((np.clip(a,0,1)*255).astype(np.uint8)).save(f'{ME}/{name}',quality=93); return f'{ME}/{name}'
def srgb(a): a=np.clip(a,0,1); return np.where(a<=.0031308,a*12.92,1.055*a**(1/2.4)-.055)
def hexs(h): return np.array([int(h[i:i+2],16)/255 for i in (0,2,4)])
def bumps(h,strength): 
    """A normal map from heights, green up."""
    gy,gx=np.gradient(h); n=np.stack([-gx*strength,gy*strength,np.ones_like(h)],-1); n/=np.linalg.norm(n,axis=-1,keepdims=True); return n*.5+.5
