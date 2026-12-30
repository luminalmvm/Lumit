"""lakesound.py: 19.1 s of water, breeze and steps on planks for Boardwalk, made from noise. Into Boardwalk.wav."""
import numpy as np,wave
R=48000; N=int(R*19.1); g=np.random.default_rng(7); t=np.arange(N)/R
def band(lo,hi):
    f=np.fft.rfft(g.standard_normal(N)); q=np.fft.rfftfreq(N,1/R); f*=np.exp(-((np.log(np.maximum(q,1))-np.log((lo*hi)**.5))/np.log((hi/lo)**.5))**2); y=np.fft.irfft(f,N); return y/np.abs(y).max()
def one():
    lap=sum(np.clip(np.sin(2*np.pi*(t/p+o)),0,1)**3*a for p,o,a in ((3.1,.1,1),(4.3,.6,.8),(2.3,.35,.5)))
    y=.3*band(250,1800)*(.45+.5*lap)+.2*band(90,420)*(1+.5*np.sin(2*np.pi*t/7.7))
    k=.35
    while k<19:
        n=int(R*.16); i=int(k*R); e=np.exp(-np.arange(n)/R*38); s=(np.sin(2*np.pi*g.uniform(95,130)*np.arange(n)/R)+.5*np.sin(2*np.pi*g.uniform(310,420)*np.arange(n)/R)+.3*g.standard_normal(n))*e*g.uniform(.08,.14)
        y[i:i+n]+=s[:max(0,N-i)][:n]; k+=g.uniform(.56,.66)
    return y
s=g.bit_generator.state; l=one(); r=l*.8+.2*one(); y=np.stack([l,r],1); y*=min(1,.33/np.abs(y).max()); print('mean',20*np.log10(np.sqrt((y**2).mean())))
w=wave.open('Boardwalk.wav','wb'); w.setnchannels(2); w.setsampwidth(2); w.setframerate(R); w.writeframes((y*32767).astype('<i2').tobytes()); w.close()
