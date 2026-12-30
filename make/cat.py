from common import *
s=Shot('Cat',frames=30)
try:
    for q in sys.argv[1:]:
        for e in s.L('effect_catalogue',query=q)['effects'][:3]: print(e['id'],'|',e['name'],'|',' '.join(f"{p['id']}={p.get('default')}"+(str(p.get('options') or '')) for p in e['params']),'| presets',e.get('presets'))
finally: s.close()
