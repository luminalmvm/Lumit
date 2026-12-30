"""Close-up: a copper diving helmet turning in deep water, a light in its window. 12 s."""
from common import *
M=300.; P=lambda x,y,z:(960+x*M,540-y*M,-z*M)      # metres (a helmet about 1.3 across, larger than life), y up
def metal(name,seed,warm,green):
    n=1024; a=fbm(n,7,seed,.55,5); b=fbm(n,6,seed+1,.6,20); g=np.random.default_rng(seed); d=np.zeros((n,n))
    for _ in range(90):
        x,y,r=g.random()*n,g.random()*n,8+50*g.random()**2; Y,X=np.ogrid[:n,:n]; q=((X-x+n/2)%n-n/2)**2+((Y-y+n/2)%n-n/2)**2; d-=np.exp(-q/(2*r*r))*(.3+.7*g.random())*r/50
    sc=np.zeros((n,n))
    for _ in range(260): x,y=g.integers(0,n,2); L=g.integers(30,220); t=g.normal()*.5; k=np.arange(L); sc[(y+(k*np.sin(t)).astype(int))%n,(x+(k*np.cos(t)).astype(int))%n]=1
    sc=gaussian_filter(sc,.6); pat=np.clip((a*.6+b*.4-.50)*6,0,1); c=(hexs(warm)*(.80+.35*b[...,None]))*(1-pat[...,None]*.0)+0; c=c*(1-pat[...,None])+hexs(green)*(.6+.7*b)[...,None]*pat[...,None]; c=c+sc[...,None]*.12
    rough=.26+.16*b+.42*pat-.08*sc; mt=1-.75*pat; four=lambda q: np.concatenate([np.concatenate([q,q[:,::-1]],1),np.concatenate([q[::-1],q[::-1,::-1]],1)],0)      # mirrored, so it has no seam
    return dict(base=jpg(f'closeup-{name}.jpg',four(c)),normal=jpg(f'closeup-{name}-n.jpg',bumps(four(gaussian_filter(d*.9+.10*b*pat,1.0)),20)),arm=jpg(f'closeup-{name}-arm.jpg',four(np.stack([1-.3*pat,rough,mt],-1))))
def window():
    """What shows behind the glass, painted round its middle: a lamp low on one side and murk."""
    h,w=512,1024; r=((np.arange(h)+.5)/h)[:,None]; q=(np.arange(w)+.5)/w*2*math.pi; x,y=r*np.cos(q),r*np.sin(q); d=np.hypot(x-.18,y+.22); e=np.hypot((x-.18)*.7,(y+.22)); n=.75+.5*fbm(1024,5,81,.5,4)[:h]
    return jpg('closeup-window.jpg',(np.exp(-(d/.13)**2)[...,None]*np.array([1,.86,.55])*1.2+np.exp(-(e/.52)**2)[...,None]*np.array([1,.40,.10])*.55*n[...,None]+np.array([.05,.035,.02]))*np.clip((1.02-r)*7,.25,1)[...,None])
def ring(R,r,z,n=96,k=20): return tube([(R*math.cos(q),R*math.sin(q),z) for q in np.linspace(0,2*math.pi,n,endpoint=False)],r,k,closed=True)
def port(R,cx,cy,cz,yaw,pitch,grille,parts):
    """A window: brass rings, bolts, glass and bars, turned to face out from the dome."""
    T=lambda m: move(move(m,0,0,.0,(-pitch,0,0)),0,0,0,(0,yaw,0)); at=lambda m: move(T(m),cx,cy,cz)
    prof=[(R*.80,-.06),(R*.80,.055),(R*.84,.075),(R*.95,.075),(R,.06),(R*1.03,.03),(R*1.03,.0),(R*1.18,-.02),(R*1.2,-.05),(R*1.2,-.12)]
    parts['Brass'].append(at(lathe(prof,96,(3,.75)))); parts['Brass'].append(at(ring(R*.88,.018,.078)))
    for i in range(12): q=2*math.pi*i/12+.1; parts['Brass'].append(at(move(lathe([(0,.03),(.016,.03),(.022,.022),(.022,0)],6),R*1.10*math.cos(q),R*1.10*math.sin(q),-.022)))
    e=np.linspace(0,.42,14); parts['Glass'].append(at(lathe([(R*.82*math.sin(q)/math.sin(.42),.004+.055*(math.cos(q)-math.cos(.42))/(1-math.cos(.42))) for q in e],72,(1,1/(R*.835)))))
    if grille:
        for k in (-.42,0,.42): x=R*k; L=R*math.sqrt(1-k*k)*.93; parts['Brass'].append(at(tube([(x,-L,.05),(x,-L*.8,.10),(x,0,.125),(x,L*.8,.10),(x,L,.05)],.0125,10)))
        parts['Brass'].append(at(tube([(-R*.93,0,.05),(-R*.75,0,.10),(0,0,.125),(R*.75,0,.10),(R*.93,0,.05)],.0125,10)))
def models():
    s=Glb(); cu=s.material('Copper',rough=1,metal=1,bump=.9,**metal('copper',21,'c9764a','4f8a7c')); br=s.material('Brass',rough=1,metal=1,bump=.5,**metal('brass',41,'d3a455','5c7f60'))
    gl=s.material('Glass',colour=(.01,.02,.022),rough=.05,coat=1,glow=(1,1,1),power=2.2,glowing=window()); dk=s.material('Inside',colour=(.03,.022,.016),rough=.8); lm=s.material('Lamp',colour=(0,0,0),glow=(1,.60,.24),power=5); p={'Copper':[],'Brass':[],'Glass':[]}
    # the dome, a little taller than round, on its collar
    R=.64; e=np.linspace(math.pi/2,-.72,64); prof=[(R*math.cos(q)*(1 if q>0 else 1-.10*q*q),R*1.07*math.sin(q)) for q in e]; p['Copper'].append(move(lathe(prof,144,(2,.8)),0,.08,0,(-90,0,0)))
    seam=[(R*1.004*math.sin(q)*0,.08+R*1.076*math.cos(q),R*1.006*math.sin(q)) for q in np.linspace(-1.5,1.5,40)]; p['Brass'].append(tube(seam,.013,10)) if 0 else None
    p['Brass'].append(move(lathe([(.46,.13),(.50,.12),(.56,.07),(.60,.05),(.62,.0),(.62,-.05),(.58,-.08)],144,(4,1)),0,-.45,0,(-90,0,0)))
    y=np.linspace(0,1,24); c=[(.60+.42*q**1.5,-.50-.42*q) for q in y]; p['Copper'].append(move(lathe([(a,b) for a,b in c],144,(2,.8)),0,0,0,(-90,0,0)))
    p['Brass'].append(move(ring(.635,.022,0),0,-.475,0,(-90,0,0)))
    for i in range(12): q=2*math.pi*i/12+.26; p['Brass'].append(move(lathe([(0,.05),(.022,.05),(.032,.04),(.032,0)],6),.70*math.cos(q),-.55,.70*math.sin(q),(-90,0,0)))
    port(.265,0,.09,.600,0,0,True,p); port(.19,.575,.12,.16,74,0,True,p); port(.19,-.575,.12,.16,-74,0,True,p); port(.17,0,.55,.40,0,46,True,p)
    # the valve, the hose elbow and a spare chain of studs
    p['Brass'].append(move(lathe([(0,.16),(.035,.16),(.05,.145),(.05,.09),(.075,.08),(.075,.02),(.10,0)],40,(3,1)),.44,-.10,.46,(0,44,0))); 
    for i in range(8): q=2*math.pi*i/8; p['Brass'].append(move(move(box(.018,.018,.05,.004),.052*math.cos(q),.052*math.sin(q),.12),.44,-.10,.46,(0,44,0)))
    p['Brass'].append(tube([(-.30,.52,-.34),(-.36,.70,-.44),(-.50,.82,-.60),(-.76,.90,-.86)],.062,24)); p['Brass'].append(tube([(-.36,.70,-.44),(-.40,.74,-.485)],.085,24))
    for k,m in (('Copper',cu),('Brass',br),('Glass',gl)): s.add(k,join(*p[k]),m)
    s.add('Inside',move(lathe([(.60*math.cos(q),.60*math.sin(q)) for q in np.linspace(math.pi/2,-.7,24)],48),0,.08,0,(-90,0,0)),dk); s.add('Lamp',move(sphere(.05,24),.10,.02,.06),lm); s.save(ME+'/closeup.glb')
    # water above and all round: bright rippling light overhead, dark below
    h,w=512,1024; e=((.5-(np.arange(h)+.5)/h)*180)[:,None]; q=fbm(1024,6,61,.55,8,True)[:h]; up=np.clip(e/90,0,1); c=hexs('04161c')*(1-up[...,None])+hexs('2f8f96')*(up**1.6)[...,None]; win=np.exp(-((90-e)/34)**2)*(.35+1.3*np.clip((q-.45)*2.4,0,1)); c=c+win[...,None]*np.array([.75,.98,.95]); Az=((np.arange(w)+.5)/w-.5)*360; side=np.exp(-((Az-118)/20)**2)[None]*np.exp(-((e-22)/26)**2); c=c+side[...,None]*np.array([.65,.95,1.0]); jpg('closeup-water.jpg',c)
def build(s,green=False):
    if green: g=s.solid('Green screen',(.03,.42,.07))
    else:
        b=s.solid('Deep water'); s.fx(b,'gradient',shape=1,start_x=1250,start_y=-120,end_x=700,end_y=1250,colours=1,colour_mixing=1,start_colour=lin('3fa3a3'),colour_2=lin('0f4d59'),position_2=42,end_colour=lin('031319'))
        r=s.solid('Light from above',blend='Add'); s.fx(r,'fractal_noise',fractal_type=1,contrast=190,brightness=-52,uniform_scaling=False,scale_width=95,scale_height=2600,rotation=17,complexity=3,evolution=s.L and [{'time':0,'value':0,'interp':'linear'},{'time':s.end-1,'value':150,'interp':'linear'}]); s.fx(r,'tint',black=[0,0,0,1],white=lin('4fb7b4')) if 0 else None; s.fx(r,'blur',radius=10); s.put(r,opacity=16)
    h=s.model(ME+'/closeup.glb','Diving helmet',units=M,at=P(0,0,0)); s.put(h,rotation_y=s.key((0,-30),(s.end-1,-12),ease=.5),rotation=s.key((0,2.5),(s.end//2,-1.2),(s.end-1,1.8),ease=.5),position_y=s.key((0,548),(s.end//2,532),(s.end-1,546),ease=.5))
    s.camera(62,[(0,P(.18,.08,4.15)),(s.end-1,P(.02,.05,3.7))],[(0,P(.10,.03,0)),(s.end-1,P(.04,.05,0))],focus=s.key((0,3.56*M),(s.end-1,3.1*M)),aperture=16)
    s.light('Surface light','area',P(1.4,2.7,1.2),lin('bff4ee'),900,aim=P(0,.1,0),size=(420,420),radius=700,fall=1500,shadow=(80,60))
    s.light('Warm lamp','area',P(-2.1,.25,1.9),lin('ff9a55'),620,aim=P(0,0,.2),size=(150,420),radius=620,fall=900,shadow=(70,60))
    s.light('Edge','area',P(1.9,.5,-1.5),lin('48d3de'),900,aim=P(0,.1,0),size=(200,600),radius=620,fall=900)
    s.light('Lamp inside','point',P(.10,.02,.12),lin('ffa04a'),95,radius=60,fall=150)
    s.around(ME+'/closeup-water.jpg',120 if not green else 100,turn=s.key((0,0),(s.end-1,8)))
    if not green:
        for nm,seed,sz,rate,bl,sp in (('Bubbles far',4,6,11,1.5,90),('Bubbles near',9,22,.9,7,170)):
            b=s.solid(nm,blend='Add'); s.fx(b,'particulate',seed=seed,emitter_shape=2,box_width=1900,box_height=40,emitter_size=100,emitter_position_y=1130,particle_speed=sp,particle_speed_jitter=40,launch_spread=14,emitter_direction=0,particle_size=sz,particle_size_jitter=70,physical_rate=rate,warm_up=14,particle_life=14,colour=lin('9fe6e2'),end_colour=lin('5fb9bb'),particle_shape=1,flake=5,flake_orientation=2,brightness=-1,glow=0); s.fx(b,'blur',radius=bl); s.put(b,opacity=55 if bl<2 else 26)
        d=s.solid('Specks',blend='Add'); s.fx(d,'particulate',seed=3,emitter_shape=2,box_width=2100,box_height=1200,emitter_size=100,physical_rate=30,warm_up=10,particle_life=10,particle_speed=14,launch_spread=180,particle_size=2.4,particle_size_jitter=80,colour=lin('8fd8d4'),end_colour=lin('8fd8d4')); s.put(d,opacity=45)
    n=s.add('adjustment','Lens'); s.fx(n,'glow',threshold=.95,radius=46,intensity=.45); s.fx(n,'chromatic_aberration',amount=1.6); s.fx(n,'vignette',amount=.4 if not green else 0,radius=.78,softness=.8); s.fx(n,'film',stock=1,mix=40,grain_amount=55)
if __name__=='__main__':
    what=sys.argv[1]
    if 'm' in what: models()
    if 'l' in what:
        s=Shot('Close-up',frames=360)
        try: build(s,'g' in what); s.look([int(q) for q in sys.argv[2].split(',')],float(sys.argv[3]) if len(sys.argv)>3 else .5,'-green' if 'g' in what else ''); s.save(B+('/Close-up on green.lum' if 'g' in what else '/Close-up.lum'))
        finally: s.close()
