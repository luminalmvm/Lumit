"""The kit from the ads, with this folder's own settings, start projects and renders."""
import os,sys,shutil,subprocess,time,json,math
C=os.path.dirname(os.path.abspath(__file__)); W=os.path.dirname(C); D=os.path.dirname(os.path.dirname(W))
for k in ('TEMP','TMP','TMPDIR'): os.environ[k]=W+'/tmp/clips-tmp'
for k in ('LUMIT_USER_DIRS','APPDATA'): os.environ[k]=W+'/tmp/clips-ud'
for p in ('/tmp/clips-tmp','/tmp/clips-ud'): os.makedirs(W+p,exist_ok=True)
sys.path[:0]=[C,D+'/.work/projects']
import r
r.H=D+'/.work/projects'; r.E=dict(os.environ)
