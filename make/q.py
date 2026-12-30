import base,sys,json,os
if os.path.exists(base.W+'/Lumit.app/Contents/MacOS/lumit-cli'): os.environ['APP']=base.W+'/Lumit.app'
import kit; kit.write('start.lum',[])
from r import Lumit
L=Lumit('start.lum')
json.dump(L.rpc('tools/list',{}),open('tools.json','w'))
names='glow lens_flare fractal_noise cloud smoke_and_fire particulate depth_of_field_pro vignette add_grain film chromatic_aberration lens_scatter gradient light_rays camera_sensor turbulent_displace gaussian_blur lens_dirt shake wiggle_transform roughen_edges stained displacement_map tritone curves colour_balance light_wrap transform flicker beam custom_shader'.split()
o={}
for n in names:
    try: o[n]=L('effect_catalogue',query=n)
    except Exception as e: o[n]=str(e)
json.dump(o,open('fx.json','w'),indent=1); L.close()
