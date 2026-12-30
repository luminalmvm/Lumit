import glob,os
from PIL import Image,ImageDraw,ImageFont
N=[('Valley','Valley, 7 s'),('Temple','Temple, 12 s'),('Close-up','Close-up, 12 s'),('Crowd','Crowd, 12 s'),('Boardwalk','Boardwalk, 19 s')]
w,h,g,t=720,405,12,44; f=ImageFont.truetype('/System/Library/Fonts/Helvetica.ttc',26); o=Image.new('RGB',(4*w+5*g,len(N)*(h+t)+g),(24,24,26)); d=ImageDraw.Draw(o)
for r,(n,l) in enumerate(N):
    y=r*(h+t)+t; d.text((g,y-34),l,(235,235,235),font=f); F=sorted(glob.glob(f'look/{n}-0*.png')); assert len(F)==4,(n,F)
    for c,p in enumerate(F): o.paste(Image.open(p).convert('RGB').resize((w,h),Image.LANCZOS),(g+c*(w+g),y))
p=os.path.expanduser('~/Documents/Dev/lumit/evidence/manual-footage/new-clips.jpg'); o.save(p,quality=90); print(p,o.size,os.path.getsize(p)//1024,'KB')
