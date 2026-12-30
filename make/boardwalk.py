"""Boardwalk: an autumn lake cut from paper, walked by hand. 19 s, 1280 by 720."""
from common import *
M=100.; P=lambda x,y,z:(640+x*M,360-y*M,-z*M); G=np.random.default_rng(23)
def paper(name,c,seed):
    """Card with fibres: a colour picture, and one bump map for them all."""
    n=512; f=fbm(n,6,seed,.7,10); q=np.random.default_rng(seed).normal(size=(n,n)); w=gaussian_filter(q,(.7,3))*2+gaussian_filter(q.T,(3,.7))*2; return jpg(f'boardwalk-{name}.jpg',hexs(c)[None,None]*(.90+.13*f+.05*w)[...,None])
def bump(): n=512; q=np.random.default_rng(9).normal(size=(n,n)); return jpg('boardwalk-n.jpg',bumps(fbm(n,7,77,.75,12)*1.0+gaussian_filter(q,1.1)*.35,1.6))
def flat(top,bot,z,t=.035,u=1.0):
    """A cut sheet between two outlines, its front, back and cut edge, facing the lens."""
    a,b=A(top,float),A(bot,float); f=np.stack([np.c_[a,0*a[:,0]+z],np.c_[b,0*b[:,0]+z]]); uv=np.stack([a,b])*u; B=[grid(f,uv)]
    if np.mean(np.cross(f[1,1:]-f[0,:-1],f[0,1:]-f[0,:-1])[:,2])<0: B=[grid(f[:,::-1],uv[:,::-1])]
    B.append((B[0][0]-A([0,0,t]),-B[0][1],B[0][2],B[0][3][:,::-1]))
    loop=np.r_[a,b[::-1]]; loop=np.r_[loop,loop[:1]]; e=np.stack([np.c_[loop,0*loop[:,0]+z],np.c_[loop,0*loop[:,0]+z-t]]); g=grid(e,np.stack([loop,loop+t])*u); g=flatn(g); B.append(g); return join(*B)
def flatn(m):
    """Hard edges: every face its own points."""
    V,N,T,F=m; v=V[F].reshape(-1,3); n=np.cross(V[F[:,1]]-V[F[:,0]],V[F[:,2]]-V[F[:,0]]); return A(v),A(norm(np.repeat(n,3,0))),A(T[F].reshape(-1,2)),np.arange(len(v)).reshape(-1,3).astype(np.uint32)
def blob(cx,cy,r,z,g,lobes=11,deep=.16,sq=.85,t=.03):
    """A scalloped piece about its middle."""
    q=np.linspace(0,2*math.pi,145); k=r*(1-deep+deep*np.abs(np.sin(q*lobes/2+g.random()*3))**.7)*(1+.10*np.sin(q*2+g.random()*6)+.07*np.sin(q*3+g.random()*6)); a=np.c_[cx+k*np.cos(q),cy+k*sq*np.sin(q)]; return flat(a,np.repeat([[cx,cy]],len(a),0),z,t)
def crowns(x0,x1,base_,r,g,step=.6,conif=0):
    """The top of a wood: the highest of many round crowns."""
    x=np.linspace(x0,x1,int((x1-x0)*42)); y=np.full(len(x),-9.); c=x0-1
    while c<x1+1:
        q=r*(.65+.7*g.random()); h=base_(c)+q*.4*g.random()
        if g.random()<conif: w=q*.62; k=np.clip(1-np.abs(x-c)/w,0,1); s=np.floor(k*5)/5; y=np.maximum(y,np.where(k>0,h-q*.3+2.1*q*(.55*k+.45*s),-9))
        else: d=np.clip(q*q-(x-c)**2,0,None); y=np.maximum(y,np.where(d>0,h+np.sqrt(d)*1.12,-9))
        c+=q*step*(.8+.5*g.random())
    return np.c_[x,np.maximum(y,base_(x))]
def leaf(cx,cy,z,s,a,g):
    q=np.linspace(0,1,13); w=np.sin(q*math.pi)**.8*.32*s; c,k=math.cos(a),math.sin(a); L=lambda sd: np.stack([cx+(q-.5)*s*c-sd*w*k,cy+(q-.5)*s*k+sd*w*c],1); m=flat(L(1),L(-1),z,.012); t=(g.normal()*16,g.normal()*22,0); return move(move(m,-cx,-cy,-z),cx,cy,z,t)
def models():
    g=G; s=Glb(); nm=bump(); C={k:s.material(k.replace('_',' ').capitalize(),base=paper(k,c,i+3),normal=nm,rough=.92,bump=.8) for i,(k,c) in enumerate(dict(sky_0='fff0cf',sky_1='fbdca4',sky_2='f6c37c',sky_3='efa65e',sun='fffaf0',hill_0='eeb27a',hill_1='de8b4d',hill_2='c4622f',hill_3='97401f',shore='5f2a1a',water_0='bfdcdf',water_1='8fc1cb',water_2='5f9fb3',water_3='3c7d99',water_4='23597a',water_5='163f5c',cream='fff3d8',plank='c99a66',plank_dark='8f6238',birch='f4ece0',ink='2b2325',gold='f2b02e',orange='e8772a',rust='b9431e',wine='7a2326',grass='c98a2c',boat='c8372d',boat_in='7c1f20').items())}
    D={}; add=lambda k,m: D.setdefault(k,[]).append(m)
    # sky: a hole in each sheet, wider as they come nearer, with the sun hung in the last
    sx,sy=.75,2.35; q=np.linspace(0,2*math.pi,181)
    add('sky_0',flat([(-14,9),(14,9)],[(-14,-3),(14,-3)],-7.4))
    for i,(k,r) in enumerate((('sky_1',1.45),('sky_2',2.45),('sky_3',3.75))):
        w=r*(1+.05*np.sin(q*5+i*2)+.035*np.sin(q*8+i)); far=np.c_[sx+15*np.cos(q),sy+15*np.sin(q)]; near=np.c_[sx+w*np.cos(q),sy+w*np.sin(q)]; add(k,flat(far,near,-7.15+i*.3))
    add('sun',flat(np.c_[sx+.72*np.cos(q),sy+.72*np.sin(q)],np.repeat([[sx,sy]],181,0),-7.2))
    for cx,cy,r,z in ((-2.6,3.35,.62,-6.0),(3.7,3.05,.72,-5.9),(-4.9,2.55,.55,-5.8)):      # clouds, flat underneath
        x=np.linspace(-1.9*r,1.9*r,120); y=np.max([np.sqrt(np.clip((r*k)**2-(x-o*r)**2,0,None)) for o,k in ((-1.15,.5),(-.45,.85),(.35,.68),(1.1,.42))],0); add('sun',flat(np.c_[cx+x,cy+y],np.c_[cx+x,cy-.05*r*np.ones(120)],z))
    # hills, then the far shore
    for i,(k,z,b,r,cf) in enumerate((('hill_0',-5.6,lambda x:1.35+.42*np.sin(x*.55+.4),.20,.3),('hill_1',-5.1,lambda x:1.02+.36*np.sin(x*.62+2.6),.27,.35),('hill_2',-4.55,lambda x:.66+.26*np.sin(x*.8+4.6),.34,.3),('hill_3',-4.0,lambda x:.36+.12*np.sin(x*1.1+1.0),.30,.45))):
        a=crowns(-9,9,b,r,g,conif=cf); add(k,flat(a,np.c_[a[:,0],0*a[:,0]-1.6],z))
    x=np.linspace(-9,9,300); add('shore',flat(np.c_[x,.14+.05*np.sin(x*2.1)+.02*np.sin(x*7)],np.c_[x,0*x-1.6],-3.7))
    # the lake, wave by wave towards us
    for i in range(11):
        z=-3.4+i*.52; k=f'water_{min(5,int(i*.56))}'; h=.02-i*.052; w=.30+.035*i; y=h+.045*np.abs(np.sin(x/w*1.57+i*1.3))**1.4+.018*np.sin(x*1.3+i); add(k,flat(np.c_[x,y],np.c_[x,0*x-1.9],z,.03))
        for _ in range(9 if i<8 else 5):      # the sun laid on the water
            cx=sx+g.normal()*(.16+.07*i)-.02*i; L=.10+.24*g.random(); qx=np.linspace(-1,1,17); add('cream',flat(np.c_[cx+qx*L,h-.06+.018*(1-qx**2)],np.c_[cx+qx*L,h-.06-.018*(1-qx**2)],z+.02,.012))
    # the boardwalk, from under our feet to the far shore
    path=lambda t:(-.95+1.5*t+.62*math.sin(t*2.7),4.2-7.7*t)
    n=74; prev=None
    for i in range(n):
        t=i/(n-1); x,z=path(t); x2,z2=path(min(1,t+.01)) if t<.99 else (x+.001,z-.05); yaw=math.degrees(math.atan2(-(x2-x),-(z2-z))); w=1.02+.05*g.normal(); add('plank' if g.random()<.72 else 'plank_dark',move(box(w,.045,.088,.006,2),x+.01*g.normal(),-.30+.006*g.normal(),z,(g.normal()*.8,yaw+g.normal()*1.3,g.normal()*.7)))
        if i%9==4:
            c,k=math.cos(math.radians(yaw)),math.sin(math.radians(yaw)); now=[]
            for sd in (-1,1): px,pz=x+sd*.52*c,z-sd*.52*k; add('plank_dark',move(box(.075,1.0,.075,.008,2),px,-.18,pz,(0,yaw,g.normal()*1.5))); now.append((px,.29,pz)); add('cream',move(box(.09,.03,.09,.006,2),px,.335,pz,(0,yaw,0)))
            if prev:
                for a,b in zip(prev,now): add('cream',tube([(a[0]+(b[0]-a[0])*u,a[1]+(b[1]-a[1])*u-.09*math.sin(u*math.pi),a[2]+(b[2]-a[2])*u) for u in np.linspace(0,1,12)],.011,8))
            prev=now
    # birches either side, their marks, crowns of leaves
    for cx,z,w,ln in ((-2.75,1.25,.17,.05),(-3.35,.2,.13,-.03),(2.62,1.55,.19,-.06),(3.45,.1,.14,.05),(-1.98,-.9,.085,.03),(2.15,-1.25,.08,-.02)):
        y=np.linspace(-1.5,4.2,90); c=cx+ln*(y+1.2)*1.6+.03*np.sin(y*2+cx); hw=w*(1-.055*(y+1.2))*(1+.05*np.sin(y*7+cx)); add('birch',flat(np.c_[c-hw,y],np.c_[c+hw,y],z,.05))
        if w<.1: q0=np.linspace(-1,1,60); r=.62; add('shore',flat(np.c_[cx+q0*r,-.34+.20*np.sqrt(np.clip(1-q0**2,0,1))],np.c_[cx+q0*r,0*q0-1.2],z+.06,.02)); [add(('grass','rust','gold')[i%3],flat(np.c_[cx-.4+i*.1+.05*u-.012*(1-u),-.22+u*(.16+.12*g.random())],np.c_[cx-.4+i*.1+.05*u+.012*(1-u),-.22+u*(.16+.12*g.random())],z+.14,.01)) for i in range(9) for u in [np.linspace(0,1,8)]]
        for _ in range(int(30*w/.17)+8):
            j=int(g.integers(4,86)); sd=g.choice([-1,1]); L=hw[j]*(.5+.9*g.random()); q0=np.linspace(0,1,9); xx=c[j]+sd*(hw[j]*.99-q0*L); th=(.012+.03*g.random())*(1-q0)**.7; add('ink',flat(np.c_[xx,y[j]+th],np.c_[xx,y[j]-th*.8],z+.012,.01))
        for bh,sd in ((1.6,1),(2.1,-1),(2.55,1)):
            j=int(np.argmin(abs(y-bh))); u=np.linspace(0,1,14); L=.9*w/.15; bx=c[j]+sd*(hw[j]*.3+u*L); by=bh+u*L*.62-.1*u*u; th=w*.26*(1-u*.8); add('birch',flat(np.c_[bx,by+th],np.c_[bx,by-th],z-.01,.03))
        for i in range(int(15+40*w)):
            r=(.24+.30*g.random())*(.55+w*3); a=g.random()*2*math.pi; d=math.sqrt(g.random())*1.25*(.5+w*3.4); bx,by=c[60]+d*math.cos(a)*1.25,2.72+.62*d*math.sin(a)+.25*w*g.random(); add(('gold','orange','rust','gold','orange')[int(g.integers(5))],blob(bx,by,r,z+.10+.42*g.random()*(1 if i%2 else -1),g,lobes=int(g.integers(9,15))))
    # leaves hung nearest the lens, reeds at the bank, leaves on the planks
    for sd in (-1,1):
        for i in range(46): x=sd*(1.7+2.1*g.random()**.8); y=2.62-.62*g.random()**2*(abs(x)-1.2)+.5*g.random(); add(('gold','orange','rust','wine')[int(g.integers(4))],leaf(x,y,2.2+.7*g.random(),.24+.16*g.random(),-1.57+g.normal()*.7,g))
        for i in range(34):
            x=sd*(1.55+2.4*g.random()); h=.5+.8*g.random(); u=np.linspace(0,1,14); b=g.normal()*.22; z=1.9+.9*g.random(); w=.028*(1-u)**.8; add(('grass','hill_1','rust','gold')[int(g.integers(4))],flat(np.c_[x+b*u*u-w,-1.15+u*h*1.15],np.c_[x+b*u*u+w,-1.15+u*h*1.15],z,.012))
        for i in range(4): add(('rust','orange','wine','shore')[i],blob(sd*(2.0+i*.62),-1.18+.1*g.random(),.42+.12*g.random(),2.05+.22*i,g,lobes=13,sq=.7))
    for i in range(30): t=g.random()*.75; x,z=path(t); m=leaf(0,0,0,.13+.06*g.random(),g.random()*6,g); add(('gold','orange','rust')[int(g.integers(3))],move(m,x+(g.random()-.5)*.85,-.262,z,(-90,0,0)))
    for k,v in D.items(): s.add(k.replace('_',' ').capitalize(),join(*v),C[k])
    s.save(ME+'/boardwalk.glb')
    b=Glb(); r=b.material('Boat',base=paper('boat','c8372d',50),normal=nm,rough=.92,bump=.8); d=b.material('Inside',base=paper('boat_in','7c1f20',51),normal=nm,rough=.92,bump=.8); c=b.material('Sail',base=paper('cream','fff3d8',52),normal=nm,rough=.92,bump=.8); q=np.linspace(-1,1,40); b.add('Back',flat(np.c_[q*.40,.13+.05*q**2],np.c_[q*.33,0*q],-.05),d); b.add('Hull',flat(np.c_[q*.42,.10+.07*q**2],np.c_[q*.30,-.11+.03*q**2],0),r); b.add('Mast',flat([(-.012,.95),(-.012,.08)],[(.012,.95),(.012,.08)],-.02),d); u=np.linspace(0,1,20); b.add('Sail',join(flat(np.c_[.03+.36*np.sin(u*1.5)*(1-.1*u),.90-.68*u],np.c_[0*u+.02,.90-.68*u],-.01),flat(np.c_[0*u-.02,.80-.58*u],np.c_[-.02-.24*np.sin(u*1.5),.80-.58*u],-.03)),c); b.save(ME+'/boardwalk-boat.glb')
    h,w=128,256; e=((.5-(np.arange(h)+.5)/h)*180)[:,None]; c=(hexs('7d8ba0')*(1-np.clip(e/90,0,1))[...,None]+hexs('e9e4dc')*np.clip(e/90,0,1)[...,None])*np.ones((1,w,1)); c[e[:,0]<0]=hexs('6a4a34'); jpg('boardwalk-room.jpg',c)
def hand(s,seed,amp,every=3):
    """A walk held in the hand: slow sway, a step twice a second, a little shiver."""
    g=np.random.default_rng(seed); f=np.arange(0,s.end+every,every); a=gaussian_filter(g.normal(size=len(f)),5)*4.2+gaussian_filter(g.normal(size=len(f)),1.4)*1.5; return f,a*amp
def build(s):
    v=s.model(ME+'/boardwalk.glb','Paper lake',units=M,at=P(0,0,0)); e=s.end-1
    b=s.model(ME+'/boardwalk-boat.glb','Boat',units=M,at=P(0,0,0)); f=np.arange(0,s.end+15,15); s.put(b,position_x=s.key((0,P(-1.55,0,0)[0]),(e,P(-.75,0,0)[0])),position_y=s.key(*[(int(q),P(0,.045+.012*math.sin(q/30*2.1),0)[1]) for q in f],ease=.4),position_z=val(P(0,0,-2.05)[2]),rotation=s.key(*[(int(q),2.2*math.sin(q/30*1.7)) for q in f],ease=.4))
    fr,hx=hand(s,1,.040); _,hy=hand(s,2,.034); _,ax=hand(s,3,.060); _,ay=hand(s,4,.055); u=fr/e; step=.016*np.abs(np.sin(fr/30*math.pi*1.9)); ex=-.62+.30*u+hx; ey=1.02+.02*u+hy+step; ez=6.55-1.35*u
    eye=[(int(k),P(a,b_,c)) for k,a,b_,c in zip(fr,ex,ey,ez)]; aim=[(int(k),P(.10+a,.72+b_,-2)) for k,a,b_ in zip(fr,ax,ay)]; s.camera(36,eye,aim,focus=s.key((0,7.0*M),(e,5.9*M)),aperture=9)
    s.light('Window','area',P(-2.6,4.2,9.0),lin('fff0d8'),5200,aim=P(0,.6,-2),size=(260,260),radius=900,fall=2400,shadow=(62,30))
    s.light('Behind the sun','point',P(.75,2.35,-6.75),lin('ffd890'),210,radius=120,fall=420)
    s.around(ME+'/boardwalk-room.jpg',80)
    for n,sd,sz,rt,sp in (('Falling leaves',5,17,2.0,46),('Leaves near',8,40,.35,80)):
        q=s.solid(n); s.fx(q,'particulate',composite_on_original=False,seed=sd,particle_shape=1,flake=3,emitter_shape=2,box_width=1500,box_height=40,emitter_size=100,emitter_position_x=640,emitter_position_y=-60,emitter_direction=180,launch_spread=40,particle_speed=sp,particle_speed_jitter=30,particle_size=sz,particle_size_jitter=35,physical_rate=rt,warm_up=16,particle_life=16,particle_life_jitter=5,colour=lin('f0a52c'),end_colour=lin('d8571f'),brightness=-3,glow=0,turbulence=60)
    n=s.add('adjustment','Lens'); s.fx(n,'glow',threshold=.95,radius=36,intensity=.25); s.fx(n,'vignette',amount=.28,radius=.82,softness=.8); s.fx(n,'film',stock=1,mix=30,grain_amount=45)
if __name__=='__main__':
    what=sys.argv[1]
    if 'm' in what: models()
    if 'l' in what:
        s=Shot('Boardwalk',w=1280,h=720,frames=573)
        try: build(s); s.look([int(q) for q in sys.argv[2].split(',')],float(sys.argv[3]) if len(sys.argv)>3 else .5); s.save(B+'/Boardwalk.lum')
        finally: s.close()
