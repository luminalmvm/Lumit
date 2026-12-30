"""film.py name [first last]: a clip in full, into renders/, with its project beside it."""
import importlib,sys,os
from common import *
S={'valley':('Valley',{'frames':210}),'temple':('Temple',{'frames':360}),'closeup':('Close-up',{'frames':360}),'crowd':('Crowd',{'frames':360}),'boardwalk':('Boardwalk',{'w':1280,'h':720,'frames':573})}
n=sys.argv[1]; name,k=S[n]; os.makedirs(B+'/renders',exist_ok=True); m=importlib.import_module(n); s=Shot(name,**k)
try: m.build(s); s.save(f'{B}/{name}.lum'); r=s.film(f'{B}/renders/{name}.mp4',frames=[int(q) for q in sys.argv[2:4]] or None)
finally: s.close()
sys.exit(r!='done')
