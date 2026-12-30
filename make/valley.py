"""Valley: low sun down a wooded valley with mist on the river. 7 s."""
from common import *
P=lambda x,y,z:(960+x,540-y,-z)          # metres, y up, z towards the lens
W,Dp=3600,5200; XC=lambda z: 210*np.sin(z/760+.6)+90*np.sin(z/310)
SUN=np.array((.055,.128,-1.0)); SUN/=np.linalg.norm(SUN)
def land(nx=721,nz=1041):
    x=np.linspace(-W/2,W/2,nx); z=np.linspace(-Dp+300,300,nz); X,Z=np.meshgrid(x,z)
    n1=zoom(fbm(512,6,3,.5,5,True),(nz/512,nx/512),order=1)[:nz,:nx]; n2=zoom(fbm(1024,8,9,.52,9),(nz/1024,nx/1024),order=1)[:nz,:nx]
    d=X-XC(Z); side=np.sign(d); a=np.abs(d)
    spur=.5+.5*np.sin(Z/330+np.where(side>0,0,2.6)+n2*3.2+a/800)         # spurs that lock like fingers down the valley
    wall=np.clip((a-55)/1150,0,None)**1.25
    near=np.clip((-Z+500)/2600,.34,1); H=(wall*(520+620*spur)+wall**.6*170*(n1-.35))*near+26*(n2-.5)*np.clip(a/120,0,1)
    H+=np.clip((-Z-3300)/1500,0,1)**2*620*(n1+.35)                        # the head of the valley closes in the haze
    H=np.where(a<34,-3.0,H); H=gaussian_filter(H,.8); return x,z,X,Z,H,a,n1,n2
def ground(x):
    xs,zs,X,Z,H,a,n1,n2=x; gy,gx=np.gradient(H,zs[1]-zs[0],xs[1]-xs[0]); slope=np.hypot(gx,gy)
    forest,grass,gold,rock=[hexs(c) for c in ('1f2f17','5d6a2c','a08a3e','6a6258')]
    m=np.clip((n2-.42)*7,0,1)[...,None]; c=forest*(1-m)+grass*m; f=np.clip(1-(a-40)/190,0,1)[...,None]*.9; c=c*(1-f)+(grass*.55+gold*.45)*f
    r=np.clip((slope-.95)*3,0,1)[...,None]; c=c*(1-r)+rock*r; c*=(.75+.5*n2)[...,None]; c=np.array(Image.fromarray((np.clip(c,0,1)*255).astype(np.uint8)).resize((2048,2900),Image.LANCZOS))/255
    g=np.random.default_rng(1).normal(size=c.shape[:2]); return jpg('valley-ground.jpg',c*(1+.10*gaussian_filter(g,1)[...,None]*3))
def cone(n,r,h,y): 
    q=np.linspace(0,2*math.pi,n+1)[:-1]; V=np.r_[np.stack([r*np.cos(q),0*q+y,r*np.sin(q)],1),[[0,y+h,0]]]; N=np.r_[np.stack([np.cos(q),0*q+.45,np.sin(q)],1),[[0,1,0]]]; F=[(i,n,(i+1)%n) for i in range(n)]; return V,norm(N),np.array(F)
def trees(x,count,near,parts,seed,big=1.):
    xs,zs,X,Z,H,a,n1,n2=x; g=np.random.default_rng(seed); u=g.random(count*6); zc=near[0]+(near[1]-near[0])*u; xc=(g.random(count*6)-.5)*np.clip(700-zc*1.15,900,W)
    i=np.clip(np.searchsorted(zs,zc),0,len(zs)-1); j=np.clip(np.searchsorted(xs,xc),0,len(xs)-1); k=(a[i,j]>62)&(g.random(len(zc))<np.where(a[i,j]<210,.10,.35+.65*(n2[i,j]<.52))); i,j,zc,xc=[q[k][:count] for q in (i,j,zc,xc)]
    s=(.7+.9*g.random(len(zc)))*big; V0=np.concatenate([p[0] for p in parts]); N0=np.concatenate([p[1] for p in parts]); o=0; F=[]
    for p in parts: F.append(p[2]+o); o+=len(p[0])
    F0=np.concatenate(F); t=g.random(len(zc))*6.28; c,q=np.cos(t),np.sin(t); w=.8+.4*g.random(len(zc))
    V=np.stack([(V0[None,:,0]*c[:,None]-V0[None,:,2]*q[:,None])*(s*w)[:,None]+xc[:,None],V0[None,:,1]*s[:,None]+H[i,j][:,None]-1,(V0[None,:,0]*q[:,None]+V0[None,:,2]*c[:,None])*(s*w)[:,None]+zc[:,None]],-1)
    N=np.stack([N0[None,:,0]*c[:,None]-N0[None,:,2]*q[:,None],np.broadcast_to(N0[None,:,1],V.shape[:2]),N0[None,:,0]*q[:,None]+N0[None,:,2]*c[:,None]],-1); hue=np.repeat(g.random(len(zc))[:,None],len(V0),1)
    T=np.stack([hue,np.broadcast_to(V0[None,:,1]/18,hue.shape)],-1); Fn=(F0[None]+np.arange(len(zc))[:,None,None]*len(V0)).reshape(-1,3); print(len(zc),'trees',len(Fn),'faces'); return A(V.reshape(-1,3)),A(N.reshape(-1,3)),A(np.clip(T,0.02,.98).reshape(-1,2)),Fn.astype(np.uint32)
def models():
    x=land(); xs,zs,X,Z,H,*_=x; g=ground(x); s=Glb(); m=s.material('Ground',base=g,rough=.95); P3=np.stack([X,H,Z],-1); uv=np.stack([(X/W+.5),(Z-zs[0])/(zs[-1]-zs[0])],-1); s.add('Land',grid(P3,uv),m)
    t=np.linspace(0,1,64); u=np.linspace(0,1,64); c=np.zeros((64,64,3)); a,b,d=hexs('16260f'),hexs('3a4a1a'),hexs('8a6a24')
    for i in range(64): q=u[i]; c[:,i]=(a*(1-q)+b*q if q<.9 else d)*(.45+.75*(1-t))[:,None] if 0 else ((a*(1-q)+b*q) if q<.93 else d)[None]*(.5+.8*t)[:,None]
    leaf=s.material('Needles',base=jpg('valley-needles.jpg',c),rough=.9)
    s.add('Near wood',trees(x,15000,(-1500,220),[cone(8,3.4,9,1.5),cone(8,2.6,7.5,6),cone(7,1.7,6,10.5)],5),leaf); s.add('Far wood',trees(x,52000,(-4600,-1300),[cone(5,3.6,15,1)],6,1.15),leaf)
    r=s.material('Water',colour=(.012,.02,.022),rough=.12,metal=0,coat=.6); z=np.linspace(-Dp+400,260,400); q=np.linspace(-46,46,5); Q=np.stack([XC(z)[:,None]+q[None],0*z[:,None]+0*q[None]-.8,z[:,None]+0*q[None]],-1); s.add('River',grid(Q,np.stack(np.broadcast_arrays(q[None]/20,z[:,None]/20),-1)),r); s.save(ME+'/valley.glb')
    # the sky the valley is lit by, warm round the sun
    h,w=256,512; e=(.5-(np.arange(h)+.5)/h)*180; az=((np.arange(w)+.5)/w-.5)*360; Az,E=np.meshgrid(az,e); k=np.exp(-((Az)**2/2600+(E-8)**2/700)); up=np.clip(E/60,0,1); c=hexs('b7a47c')[None,None]*(1-up[...,None])+hexs('4f78a8')[None,None]*up[...,None]; c=np.where(E[...,None]<0,hexs('2a2c1a'),c); c=c+k[...,None]*np.array([.5,.32,.08]); jpg('valley-sky.png'.replace('png','jpg'),c)
EYE=(P(-60,236,330),P(30,262,60)); AIM=(P(40,205,-1800),P(75,222,-1800)); MM=27
def mist():
    h,w=512,2048; f=np.concatenate([fbm(1024,6,71,.55,3)[256:768],fbm(1024,6,72,.55,3)[256:768]],1); x=np.linspace(0,1,1024); f[:,512:1536]=f[:,512:1536] if 0 else f[:,512:1536]; y=np.linspace(0,1,h)[:,None]; q=np.linspace(-1,1,w)[None]; a=np.clip((gaussian_filter(f,6)-.38)*2.6,0,1)*np.sin(np.clip(y*1.25-.05,0,1)*math.pi)**1.4*np.clip((1-abs(q))*2.2,0,1)**1.5; im=np.dstack([np.ones((h,w,3))*np.array([1,.90,.76]),a*.85]); Image.fromarray((np.clip(im,0,1)*255).astype(np.uint8),'RGBA').save(ME+'/valley-mist.png')
def build(s):
    sky=s.solid('Sky'); s.fx(sky,'gradient',start_y=0,end_y=560,colours=3,colour_mixing=1,start_colour=lin('4d7fb4'),colour_2=lin('9db9c4'),position_2=42,colour_3=lin('f0d6a4'),position_3=74,colour_4=lin('ffd893'),end_colour=lin('ffd893'))
    e=s.end-1; at=[s.project(np.array(EYE[k])+np.array((SUN[0],-SUN[1],-SUN[2]))*1e6,EYE[k],AIM[k],MM) for k in (0,1)]; print('sun',at)
    for n,r,o in (('Sun glow',760,70),('Sun',54,100)):
        q=s.solid(n,blend='Add'); s.fx(q,'gradient',shape=1,start_x=fk((0,at[0][0]),(e,at[1][0])),start_y=fk((0,at[0][1]),(e,at[1][1])),end_x=fk((0,at[0][0]+r),(e,at[1][0]+r)),end_y=fk((0,at[0][1]),(e,at[1][1])),colour_mixing=1,start_colour=lin('ffe3ad') if r<99 else lin('e09a4a'),end_colour=lin('000000')); s.put(q,opacity=o)
    s.model(ME+'/valley.glb','Valley',units=1,at=P(0,0,0))
    s.camera(MM,[(0,EYE[0]),(e,EYE[1])],[(0,AIM[0]),(e,AIM[1])])
    for i,(x,y,z,k,o,d) in enumerate(((60,40,-560,34,30,16),(-120,60,-980,52,42,-22),(120,93,-1600,80,55,26))):
        m=s.footage(ME+'/valley-mist.png','Mist '+'ABCD'[i]); s.write(m,switches={'three_d':True,'accepts_lights':False},transform={'material':{'casts_shadows':'off'}}); p=P(x,y,z); s.put(m,anchor_x=1024,anchor_y=256,position_x=s.key((0,p[0]-d),(e,p[0]+d)),position_y=p[1],position_z=p[2],scale_x=k,scale_y=k*.62,opacity=o)
    c=P(0,0,-1500); a=P(*(np.array((0,0,-1500))+SUN*6000))
    s.light('Low sun','parallel',a,lin('ffc987'),330,aim=c,shadow=(100,18),haze={'amount':val(170),'density':val(8),'colour':[val(q) for q in lin('f3dcc0')[:3]],'falloff':val(30),'scatter':val(66),'noise':val(45),'noise_size':val(520),'noise_speed':val(14)})
    s.around(ME+'/valley-sky.jpg',105,turn=0)
    n=s.add('adjustment','Lens'); s.fx(n,'lens_flare',light_x=fk((0,at[0][0]),(e,at[1][0])),light_y=fk((0,at[0][1]),(e,at[1][1])),intensity=.06); s.fx(n,'lens_scatter','Gentle bloom',amount=.7); s.fx(n,'vignette',amount=.32,radius=.8,softness=.8); s.fx(n,'film',stock=1,mix=45,grain_amount=55)
if __name__=='__main__':
    what=sys.argv[1]
    if 'm' in what: models()
    if 'l' in what:
        s=Shot('Valley',frames=210)
        try: build(s); s.look([int(q) for q in sys.argv[2].split(',')],float(sys.argv[3]) if len(sys.argv)>3 else .5); s.save(B+'/Valley.lum')
        finally: s.close()
