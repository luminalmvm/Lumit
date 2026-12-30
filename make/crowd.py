"""Crowd: a festival crowd against the lamps, one singer in the light. 12 s, a beat every half second."""
from common import *
M=100.; P=lambda x,y,z:(960+x*M,540-y*M,-z*M)      # metres, y up from the ground, the stage away from the lens
def blob(rx,ry,rz,n=18):
    m=sphere(1,n); V=m[0]*A([rx,ry,rz]); return A(V),A(norm(m[1]/A([rx,ry,rz]))),m[2],m[3]
def limb(pts,r): return tube(pts,r,8)
def person(g,arms):
    """Head, hair, neck, shoulders and arms of someone seen from behind, feet at nought."""
    h=1.52+.26*g.random(); w=.21+.04*g.random(); B=[]; lean=g.normal()*.05; S=[]
    B.append(move(blob(.088,.118,.10,20),lean*1.2,h+.02,0)); k=g.random()
    if k<.35: B.append(move(blob(.115,.15,.115,16),lean*1.2,h+.015,-.02)); B.append(move(blob(.10,.20,.06,14),lean,h-.17,.06))
    elif k<.5: B.append(move(blob(.055,.055,.055,12),lean*1.2,h+.15,.04)); B.append(move(blob(.098,.112,.108,14),lean*1.2,h+.035,.0))
    elif k<.72: B.append(move(blob(.102,.07,.112,16),lean*1.2,h+.09,0)); B.append(move(box(.15,.014,.12,.006),lean*1.2,h+.075,-.14))
    else:
        q=blob(.101,.112,.112,26); V=q[0]*(1+.05*np.sin(q[0][:,[0]]*95+h*50)*np.sin(q[0][:,[1]]*80)*np.sin(q[0][:,[2]]*88+w*90)); B.append(move((A(V),q[1],q[2],q[3]),lean*1.2,h+.048,.012))
    B.append(limb([(lean,h-.05,0),(lean*.6,h-.19,.01)],.052)); B.append(move(blob(w,.10,.12,18),lean*.5,h-.25,0)); B.append(move(blob(w*.86,.42,.13,18),0,h-.58,0)); B.append(move(blob(w*.75,.45,.13,14),0,h-1.1,0))
    for sd in (-1,1):
        sh=(sd*(w-.03)+lean*.5,h-.24,0)
        if arms>.5 or (arms>.25 and sd>0):
            a=g.random()*.35+.1; e=(sh[0]+sd*.17*a*2,sh[1]+.22,-.06); f=(e[0]-sd*.05*g.random(),e[1]+.27,-.07+g.normal()*.03); B.append(limb([sh,e],.046)); B.append(limb([e,f],.036)); 
            if g.random()<.22: B.append(move(box(.078,.155,.012,.004),f[0],f[1]+.08,f[2])); S.append(move(box(.068,.140,.002),f[0],f[1]+.08,f[2]+.0075))
            else:
                B.append(move(blob(.034,.05,.02,10),f[0],f[1]+.045,f[2])); 
                for q in ((-.02,.02) if g.random()<.6 else (-.03,-.012,.006,.024)): B.append(limb([(f[0]+q,f[1]+.07,f[2]),(f[0]+q*1.7,f[1]+.145,f[2])],.0085))
        else: B.append(limb([sh,(sh[0]+sd*.05,sh[1]-.3,-.02)],.05)); B.append(limb([(sh[0]+sd*.05,sh[1]-.3,-.02),(sh[0]*.8,sh[1]-.36,-.24)],.04))
    return join(*B),(join(*S) if S else None)
def models():
    g=np.random.default_rng(12); people=[person(g,g.random()) for _ in range(26)]; far=[person(g,.3+.7*g.random()) for _ in range(10)]
    G=[[] for _ in range(9)]; H=[[] for _ in range(9)]; n=0
    for r in range(15):
        z=3.6-r*.86; m=int(8+r*1.9); w=2.6+r*.92
        for c in range(m):
            x=(c-(m-1)/2)*2*w/m+g.normal()*.10; 
            if r<2 and abs(x-.35)<.62: continue
            k=(0 if r<2 else 3 if r<6 else 6)+int(g.integers(3)); b,p=people[int(g.integers(26))]; a=(x,-.04*g.random()-(.10 if r<2 else 0),z+g.normal()*.12,(0,g.normal()*14,0),.97+.07*g.random()); G[k].append(move(b,*a)); n+=1
            if p: H[k].append(move(p,*a))
    for i,q in enumerate(G): s=Glb(); m=s.material('Coats',colour=(.020,.021,.028),rough=.62); s.add('People',join(*q),m); H[i] and s.add('Phone screens',join(*H[i]),s.material('Screen',colour=(.01,.01,.01),rough=.2,glow=(.55,.72,1),power=.8)); s.save(f'{ME}/crowd-{i}.glb')
    print(n,'people')
    s=Glb(); dk=s.material('Black steel',colour=(.03,.03,.035),metal=.8,rough=.42); fl=s.material('Stage',colour=(.03,.03,.035),rough=.35); lens=s.material('Lamp glass',colour=(0,0,0),glow=(.75,.88,1),power=9); warm=s.material('Blinder',colour=(0,0,0),glow=(1,.72,.40),power=6); B=[]
    s.add('Stage',join(move(box(15,1.25,5,.03),0,.62,-13.2),move(box(3.4,.45,1.8,.03),0,1.47,-14.4),move(box(1.7,.9,.7,.03),-3.6,1.70,-12.9),move(box(1.7,.9,.7,.03),3.6,1.70,-12.9)),fl)
    for y in (6.4,6.95):
        for z in (-12.4,-12.95): B.append(limb([(-8.4,y,z),(8.4,y,z)],.035))
    for i in range(34): x=-8.4+i*.5; B.append(limb([(x,6.4,-12.4),(x+.5,6.95,-12.4)],.016)); B.append(limb([(x,6.95,-12.95),(x+.5,6.4,-12.95)],.016))
    for x in (-8.4,8.4):
        for dx in (-.27,.27): B.append(limb([(x+dx,0,-12.6),(x+dx,7.2,-12.6)],.035))
        for i in range(14): B.append(limb([(x-.27,i*.5,-12.6),(x+.27,i*.5+.5,-12.6)],.016))
        for k in range(6): B.append(move(box(1.15,.36,.7,.02),x*.80,6.1-k*.38,-11.9,(4+k*3,0,0)))
    L=[]
    for x in LAMPS: B.append(move(lathe([(0,.10),(.13,.10),(.15,.05),(.15,-.22),(.08,-.32),(0,-.32)],20),x,6.12,-12.4,(38,0,0))); L.append(move(lathe([(0,.11),(.115,.11)],20),x,6.12,-12.4,(38,0,0)))
    s.add('Rig',join(*B),dk); s.add('Lamps',join(*L),lens); W=[]
    for x in (-5.2,-1.75,1.75,5.2):
        for i in range(2):
            for k in range(3): W.append(move(lathe([(0,.02),(.085,.02)],14),x+i*.24-.12,1.55+k*.24,-15.2))
    s.add('Blinders',join(*W),warm)
    # the singer, facing us, one arm up to the mic
    b=person(np.random.default_rng(4),0)[0]; b=move(b,0,0,0,(0,180,0)); s.add('Singer',join(move(b,0,1.25,-11.6),limb([(-.2,2.55,-11.6),(-.33,2.62,-11.4),(-.06,2.77,-11.36)],.045),limb([(-.03,2.79,-11.36),(.0,2.80,-11.28)],.02),limb([(.18,2.5,-11.6),(.62,2.72,-11.5),(.85,3.12,-11.45)],.042)),s.material('Jacket',colour=(.10,.09,.09),rough=.5)); s.save(ME+'/crowd-stage.glb')
LAMPS=(-5.2,-3.1,-1.05,1.05,3.1,5.2)
def build(s):
    b=s.solid('Dark'); s.fx(b,'gradient',shape=1,start_x=960,start_y=430,end_x=1900,end_y=1100,colour_mixing=1,start_colour=lin('0b1c4a'),end_colour=lin('02040c'))
    s.model(ME+'/crowd-stage.glb','Stage',units=M,at=P(0,0,0))
    beat=15
    for i in range(9):
        hop=(.045,.07,.06)[i%3]*M; off=(0,1,-1)[i%3]; k=[]; f=-beat+off
        while f<s.end+beat: k+=[(f,0,.45,.45),(f+beat*.5,hop*(1 if (f//beat)%2==0 or i%3==1 else .55),.45,.45)]; f+=beat
        k=[(max(a,0) if j else 0,b,c,d) for j,(a,b,c,d) in enumerate(q for q in k if q[0]>=-.01 or 0)] or k; x,y,z=P(0,0,0)
        h=s.model(f'{ME}/crowd-{i}.glb',('Front row','Middle rows','Back rows')[i//3]+f' {i%3+1}',units=M,at=(x,y,z)); s.put(h,position_y=K(*[(a,y-b,c,d) for a,b,c,d in k]),position_x=s.key((0,x-3),(s.end-1,x+3)))
    s.camera(30,[(0,P(-.35,1.86,6.3)),(s.end-1,P(.55,1.98,5.3))],[(0,P(.1,2.75,-12)),(s.end-1,P(0,2.9,-12))],focus=s.key((0,1700),(s.end-1,1600)),aperture=22)
    hz=lambda a,d: {'amount':val(a),'density':val(d),'scatter':val(48),'noise':val(48),'noise_size':val(240),'noise_speed':val(26)}
    g=np.random.default_rng(2); blue,ice=lin('2f63ff'),lin('a9ccff')
    for i,x in enumerate(LAMPS):
        c=blue if i%2 else ice; ph=i*.8; t=np.arange(0,s.end+15,15); ax=[(int(f),P(x*.55+2.4*math.sin(f/s.end*2*math.pi*2+ph),0,0)[0]) for f in t]; az=[(int(f),P(0,0,-.9+3.3*math.sin(f/s.end*2*math.pi*1.5+ph*1.7))[2]) for f in t]
        j=s.light(f'Beam {i+1}','spot',P(x*.985,5.78,-11.95),c,(2100 if i%2 else 1300),aim=P(x*.5,.6,2),cone=13 if i%2 else 11,feather=45,shadow=(100,10),haze=hz(260,26)); a=s.L('layer_read',comp=s.c,layer=j)['kind']['Light']['light']; a['point_of_interest']=[s.key(*ax,ease=.4),val(P(0,.4,0)[1]),s.key(*az,ease=.4)]; s.write(j,kind={'Light':{'light':a}})
    s.light('Follow spot','spot',P(-1.5,9.5,3),lin('ffe2b8'),2600,aim=P(0,2.3,-11.6),cone=7,feather=30,shadow=(90,10))
    for n,x in (('Left',-3.4),('Right',3.4)): s.light(n+' warm wash','point',P(x,1.9,-14.6),lin('ff9a4c'),420,radius=80,fall=900,haze=hz(30,16))
    s.light('Back light','area',P(0,5.2,-12),lin('7fa5ff'),2600,aim=P(0,1.5,2),size=(1400,200),radius=700,fall=1600); s.light('Room','ambient',(0,0,0),lin('24386e'),12)
    for nm,sd,sz,rate,bl in (('Confetti',4,9,20,0),('Confetti near',7,26,3,7)):
        c=s.solid(nm,blend='Normal'); s.fx(c,'particulate',composite_on_original=False,seed=sd,emitter_shape=2,box_width=2100,box_height=60,emitter_size=100,emitter_position_y=-60,emitter_direction=180,launch_spread=30,particle_speed=120 if bl<1 else 230,particle_speed_jitter=40,particle_size=sz,particle_size_jitter=50,physical_rate=rate,warm_up=10,particle_life=11,particle_shape=1,flake=1,brightness=-3,glow=0,composition_lights=True,colour=lin('ffd58a'),end_colour=lin('ffb95e'))
        if bl: s.fx(c,'blur',radius=bl)
    n=s.add('adjustment','Lens'); s.fx(n,'glow',threshold=.85,radius=70,intensity=.6); s.fx(n,'lens_scatter','City lights',amount=.7); s.fx(n,'chromatic_aberration',amount=1.6); s.fx(n,'vignette',amount=.42,radius=.78,softness=.8); s.fx(n,'film',stock=3,mix=40,grain_amount=60)
if __name__=='__main__':
    what=sys.argv[1]
    if 'm' in what: models()
    if 'l' in what:
        s=Shot('Crowd',frames=360)
        try: build(s); s.look([int(q) for q in sys.argv[2].split(',')],float(sys.argv[3]) if len(sys.argv)>3 else .5); s.save(B+'/Crowd.lum')
        finally: s.close()
