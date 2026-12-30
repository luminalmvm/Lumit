"""Temple: a ruined moon gate on its steps, fires either side, the moon behind. 12 s."""
from common import *
M=100.; P=lambda x,y,z:(960+x*M,540-y*M,-z*M)      # metres, y up from the ground
def stone(name,tone,seed,cracks=1.):
    n=1024; a=fbm(n,8,seed,.55,4); b=fbm(n,7,seed+1,.6,16); r=fbm(n,5,seed+2,.5,6,True); k=np.clip((r-.80)*9,0,1)*cracks; h=.55*a+.35*b-.55*k
    t=hexs(tone); c=t[None,None]*(.35+.95*a+.45*(b-.5))[...,None]; m=np.clip((fbm(n,6,seed+3,.55,5)-.52)*5,0,1)[...,None]*.55; c=c*(1-m)+hexs('5d6446')*(.5+.7*b)[...,None]*m; c*=(1-.6*k)[...,None]
    rough=.72+.25*b; arm=np.stack([1-.5*k,rough,0*k],-1); return dict(base=jpg(f'temple-{name}.jpg',c),normal=jpg(f'temple-{name}-n.jpg',bumps(gaussian_filter(h,.8),26)),arm=jpg(f'temple-{name}-arm.jpg',arm))
def chip(m,g,by):
    """Nudge a block's points so no two are alike."""
    V=m[0].copy(); f=g.random(3)*20; V+=by*np.stack([np.sin(V[:,1]*7+f[0])+np.sin(V[:,2]*9+f[1]),np.sin(V[:,0]*8+f[1])+np.sin(V[:,2]*6+f[2]),np.sin(V[:,0]*6+f[2])+np.sin(V[:,1]*9+f[0])],-1)/2; uv=m[2]+g.random(2); return A(V),m[1],A(uv),m[3]
def models():
    g=np.random.default_rng(7); s=Glb(); st=s.material('Stone',rough=1,metal=1,bump=1.2,**stone('stone','8c8478',11)); fl=s.material('Paving',rough=1,metal=1,bump=1.3,**stone('paving','6f6a63',31)); br=s.material('Iron',colour=(.05,.045,.04),metal=1,rough=.45)
    B=[]
    # the ground, slab by slab, and nine steps
    for i in range(-9,10):
        for k in range(-3,13): B.append(chip(move(box(.98,.3,.98,.03,2,1.6),i*1.0+(.5 if k%2 else 0),-.15+g.normal()*.014,k*1.0,(g.normal()*.8,0,g.normal()*.8)),g,.008))
    s.add('Ground',join(*B),fl); B=[]
    for n in range(8):
        w=9.4-n*.42; m=7
        for i in range(m): B.append(chip(move(box(w/m-.02,.24,.62,.035,2,1.3),(i-(m-1)/2)*w/m,.12+n*.23,-.6-n*.42,(g.normal()*.5,g.normal()*.5,g.normal()*.5)),g,.012))
    s.add('Steps',join(*B),st); B=[]; top=1.84; zc=-4.9; R=2.45; cy=top+R*.93
    # the gate: a ring of wedge stones, then walls either side with their tops gone
    for ring,(r0,r1,cnt) in enumerate(((R,R+.62,26),(R+.64,R+1.08,34))):
        for i in range(cnt):
            q=2*math.pi*(i+.5)/cnt-math.pi/2; 
            if ring and (abs(math.degrees(q)-62)<16 or abs(math.degrees(q)-90)<9): continue
            w=2*math.pi*(r0+r1)/2/cnt-.02; b=box(w,r1-r0,1.15 if not ring else .95,.04,2,1.2); rr=(r0+r1)/2+g.normal()*.018
            B.append(chip(move(b,rr*math.cos(q),cy+rr*math.sin(q),zc,(0,0,math.degrees(q)-90)),g,.02))
    s.add('Moon gate',join(*B),st); B=[]
    for sd in (-1,1):
        for row in range(15):
            y=top+.21+row*.42
            for c in range(9):
                x=sd*(1.0+c*.78+(.39 if row%2 else 0)); 
                if math.hypot(x,y-cy)<R+1.18: continue
                lim=6.4-.55*abs(abs(x)-3.4)-.35*math.sin(x*2.1+sd)-.3*g.random()-(1.7 if sd>0 else 0)
                if y>lim: continue
                B.append(chip(move(box(.76,.40,.9,.035,2,1.2),x,y,zc-.05+g.normal()*.03,(0,g.normal()*1.2,g.normal()*.6)),g,.014))
    s.add('Walls',join(*B),st); B=[]
    for x,z,h in ((-4.3,-1.6,5.6),(4.3,-1.6,2.5),(-5.0,2.2,1.5),(5.0,2.2,6.2)):
        th=np.linspace(0,2*math.pi,97); ys=np.linspace(0,h,int(h/.09)); r=.47*(1-.10*(ys/6))[:,None]*(1+.045*np.abs(np.sin(th*10)))[None]-.05; r=r+.02*np.sin(ys*5+x)[:,None]
        for d in np.arange(1.2,h,1.25): r[np.abs(ys-d)<.05]*=.94
        j=.0+.28*(np.sin(th*2+x)+np.sin(th*5)*.4); Y=ys[:,None]+np.where(ys[:,None]>h-.4,j[None]*(ys[:,None]-h+.4)/.4,0); Q=np.stack([r*np.cos(th),Y,-r*np.sin(th)],-1); q=grid(Q,np.stack(np.broadcast_arrays(th/2/math.pi*2.4,ys[:,None]/1.3),-1),True); B.append(move(q,x,.3,z)); B.append(chip(move(box(1.35,.32,1.35,.05,2,1.2),x,.15,z),g,.01))
        cap=lathe([(0,0),(.40,0)],48); B.append(move(cap,x,h-.2,z,(-90,0,0)))
    for x,y,z,t,h in ((2.9,.42,1.7,(0,25,86),.42),(-2.6,.2,2.9,(20,40,12),.0),(3.6,.2,3.3,(10,70,30),.0)): 
        B.append(chip(move(box(.8,.42,.6,.05,2,1.2),x,y,z,t),g,.05))
    s.add('Columns',join(*B),st); BR=[]
    for n,x in (('Left brazier',-3.05),('Right brazier',3.05)):
        bowl=lathe([(0,0),(.20,.02),(.38,.12),(.47,.28),(.50,.36),(.46,.36),(.42,.28),(.30,.16),(0,.10)],64); parts=[move(bowl,x,1.02,.35,(-90,0,0))]
        for a in range(3): q=a*2*math.pi/3+.4; parts.append(tube([(x+.52*math.cos(q),0,.35+.52*math.sin(q)),(x+.20*math.cos(q),.75,.35+.20*math.sin(q)),(x+.36*math.cos(q),1.16,.35+.36*math.sin(q))],.028,10))
        BR.append((n,join(*parts)))
    s.save(ME+'/temple.glb'); s=Glb(); br=s.material('Iron',colour=(.05,.045,.04),metal=1,rough=.45); [s.add(n,m,br) for n,m in BR]; s.save(ME+'/temple-braziers.glb')
    # the moon: seas, rays and craters
    n=1024; y,x=np.mgrid[-1:1:n*1j,-1:1:n*1j]; r=np.hypot(x,y); sea=np.clip((fbm(n,6,51,.5,3)-.47)*4,0,1); c=.86-.42*sea+.16*(fbm(n,7,52,.6,10)-.5); rng=np.random.default_rng(5)
    for _ in range(420):
        a,b,d=rng.uniform(-.95,.95),rng.uniform(-.95,.95),.008+.05*rng.random()**4; q=np.hypot(x-a,y-b)/d; c+=.05*np.exp(-((q-1)/.30)**2)-.05*(q<.9)*(1-q)
    c*=np.sqrt(np.clip(1-r**2,0,1))**.35; al=np.clip((.985-r)*140,0,1); im=np.dstack([c[...,None]*np.array([1,.965,.90]),al]); Image.fromarray((np.clip(im,0,1)*255).astype(np.uint8),'RGBA').save(ME+'/temple-moon.png')
    h,w=128,256; e=((.5-(np.arange(h)+.5)/h)*180)[:,None]; c=np.where((e<0)[...,None],hexs('0c0e12'),hexs('16243c')*(1-.4*np.clip(e/90,0,1))[...,None])*np.ones((1,w,1)); jpg('temple-sky.jpg',c)
def flick(s,base_,seed,amount=.22):
    g=np.random.default_rng(seed); f=np.arange(0,s.end+3,3); v=base_*(1+amount*gaussian_filter(g.normal(size=len(f)),.8)*1.6); return s.key(*[(int(a),float(b)) for a,b in zip(f,v)])
EYE=(P(-1.2,2.2,10.6),P(-.4,2.35,8.4)); AIM=(P(.1,3.35,-4),P(.1,3.45,-4))
def build(s):
    sky=s.solid('Night'); s.fx(sky,'gradient',start_y=0,end_y=900,colours=1,colour_mixing=1,start_colour=lin('050a18'),colour_2=lin('0e1b33'),position_2=60,end_colour=lin('1c3150'))
    e=s.end-1; at=[s.project(P(3.4,11.7,-60),EYE[k],AIM[k],26) for k in (0,1)]; moon=s.footage(ME+'/temple-moon.png','Moon'); s.put(moon,anchor_x=512,anchor_y=512,position_x=s.key((0,at[0][0]),(e,at[1][0])),position_y=s.key((0,at[0][1]),(e,at[1][1])),scale_x=s.key((0,37),(e,39)),scale_y=s.key((0,37),(e,39))); s.fx(moon,'exposure',stops=-.1)
    s.model(ME+'/temple.glb','Moon gate',units=M,at=P(0,0,0))
    s.model(ME+'/temple-braziers.glb','Braziers',units=M,at=P(0,0,0),shadow='off')
    s.camera(26,[(0,EYE[0]),(e,EYE[1])],[(0,AIM[0]),(e,AIM[1])],focus=s.key((0,1420),(e,1240)),aperture=20)
    W=lin('ff8a34'); hz=lambda a,d,n=50: {'amount':val(a),'density':val(d),'falloff':val(26),'scatter':val(60),'noise':val(n),'noise_size':val(260),'noise_speed':val(16)}
    s.light('Moonlight','spot',P(.4,11.0,-16),lin('9fc0f0'),520,aim=P(0,1.0,1),cone=50,feather=40,shadow=(100,14),haze={**hz(300,10),'colour':[val(q) for q in lin('8fb4ee')[:3]]})
    for n,x,sd in (('Left fire',-3.05,3),('Right fire',3.05,8)):
        i=s.light(n+' light','point',P(x,2.35,.6),W,100,radius=25,fall=900,shadow=(92,40),haze={**hz(9,10),'colour':[val(q) for q in lin('ff9a4a')[:3]]}); s.L('layer_keys',comp=s.c,layer=i,property='intensity',keys=[{'time':k['f'],'value':k['v'],'interp':'linear'} for k in fl(sd,s.end)]) if 0 else s.write(i,kind={'Light':{'light':{**s.L('layer_read',comp=s.c,layer=i)['kind']['Light']['light'],'intensity_pct':flick(s,120,sd)}}})
        b=s.solid(n,three=True,w=220,h=330); s.write(b,switches={'three_d':True,'accepts_lights':False},transform={'material':{'casts_shadows':'off'}}); s.put(b,anchor_x=110,anchor_y=165,**dict(zip(('position_x','position_y','position_z'),P(x,1.18+1.62,.35)))); s.fx(b,'smoke','Torch',seed=sd,resolution=1,pre_run=2,emit_size=62,fire_brightness=150)
    s.around(ME+'/temple-sky.jpg',30)
    e=s.solid('Embers',blend='Add'); s.fx(e,'particulate','Ember',composite_on_original=False,physical_rate=26,emitter_shape=2,box_width=1300,box_height=60,emitter_size=100,emitter_position_y=900,particle_speed=150,particle_size=2.4,particle_size_jitter=35,depth_of_field=2,warm_up=6,particle_life=6)
    n=s.add('adjustment','Lens'); s.fx(n,'glow',threshold=.9,radius=60,intensity=.5); s.fx(n,'lens_scatter','Gentle bloom',amount=.8); s.fx(n,'vignette',amount=.45,radius=.75,softness=.8); s.fx(n,'film',stock=3,mix=45,grain_amount=60)
if __name__=='__main__':
    what=sys.argv[1]
    if 'm' in what: models()
    if 'l' in what:
        s=Shot('Temple',frames=360)
        try: build(s); s.look([int(q) for q in sys.argv[2].split(',')],float(sys.argv[3]) if len(sys.argv)>3 else .5); s.save(B+'/Temple.lum')
        finally: s.close()
