"""watch.py Name: a sheet of a clip over time, a run of close frames, and any jump, flash or frozen frame between neighbours."""
import sys,subprocess as S,numpy as np
from PIL import Image,ImageDraw
n=sys.argv[1]; f=f'renders/{n}.mp4'
p=S.run(['ffprobe','-v','error','-count_packets','-select_streams','v','-show_entries','stream=codec_name,width,height,avg_frame_rate,nb_read_packets,duration,color_space,color_transfer','-of','default=nw=1',f],capture_output=True,text=True).stdout.replace('\n',' '); print(p)
w,h=480,270; raw=S.run(['ffmpeg','-v','error','-i',f,'-vf',f'scale={w}:{h}','-f','rawvideo','-pix_fmt','rgb24','-'],capture_output=True).stdout
a=np.frombuffer(raw,np.uint8).reshape(-1,h,w,3); g=a.astype(np.float32).mean(3); d=np.abs(np.diff(g,axis=0)).mean((1,2)); m=g.mean((1,2))
med=np.array([np.median(d[max(0,i-8):i+9]) for i in range(len(d))]); print(len(a),'frames; change mean %.2f max %.2f at %d; min %.3f at %d'%(d.mean(),d.max(),d.argmax()+1,d.min(),d.argmin()+1)); print('jumps',[(int(i+1),round(float(d[i]),2),round(float(med[i]),2)) for i in np.where(d>med*2+.4)[0]][:20]); print('still',[int(i+1) for i in np.where(d<.02)[0]][:20]); print('brightness %.1f to %.1f, biggest step %.2f'%(m.min(),m.max(),np.abs(np.diff(m)).max()))
N=len(a); pick=[round(i*(N-1)/11) for i in range(12)]; k=N//2; run=[k+i for i in range(8)]
s=Image.new('RGB',(w*4+12,h*5+16)); dr=ImageDraw.Draw(s)
for i,q in enumerate(pick+run): x,y=i%4*(w+4),i//4*(h+4); s.paste(Image.fromarray(a[q]),(x,y)); dr.text((x+6,y+4),str(q),fill='white')
s.save('look/watch.png')
