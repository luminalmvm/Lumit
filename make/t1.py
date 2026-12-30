from temple import *
s=Shot('T1',frames=360)
try:
    build(s); by={l['name']:l['id'] for l in s.L('comp_get',comp=s.c)['layers']}; print(list(by))
    def vis(n,v): s.write(by[n],switches={'visible':v})
    def only(tag,*hide):
        for n in hide: vis(n,False)
        s.look([60],.2,'-'+tag)
        for n in hide: vis(n,True)
    only('1fires','Moonlight'); only('2moon','Left fire light','Right fire light'); only('3nolights','Moonlight','Left fire light','Right fire light'); only('4noenv','Environment'); only('5nomodel','Moon gate'); only('6nolens','Lens'); only('7noembers','Embers','Left fire','Right fire')
    for n in ('Moonlight','Left fire light','Right fire light'):
        L=s.L('layer_read',comp=s.c,layer=by[n])['kind']['Light']['light']; L['haze']['amount']=val(0); s.write(by[n],kind={'Light':{'light':L}})
    s.look([60],.2,'-8nohaze')
finally: s.close()
