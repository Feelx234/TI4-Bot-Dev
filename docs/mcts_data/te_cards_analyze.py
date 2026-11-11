import json,sys,math,random
def load(f):
    d={}
    for l in open(f):
        r=json.loads(l); d[r['id'].split('-')[-1]]=r
    return d
def seatstat(d):
    out={}
    for k,r in d.items():
        p=r['place']; out[k]=(r['z'][p],r['vp'][p],r['error'],r['finished'])
    return out
def ci(xs):
    n=len(xs);m=sum(xs)/n;v=sum((x-m)**2 for x in xs)/(n-1);return m,1.96*math.sqrt(v/n)
a=seatstat(load(sys.argv[1]));b=seatstat(load(sys.argv[2]))
ks=sorted(set(a)&set(b),key=int)
for nm,s in((sys.argv[1],a),(sys.argv[2],b)):
    z=[s[k][0] for k in ks];vp=[s[k][1] for k in ks]
    print(nm,'n',len(ks),'win %.1f±%.1f'%(100*ci(z)[0],100*ci(z)[1]),'vp %.2f'%(sum(vp)/len(vp)),'err',sum(1 for k in ks if s[k][2]),'unfin',sum(1 for k in ks if not s[k][3]))
dz=[a[k][0]-b[k][0] for k in ks];dv=[a[k][1]-b[k][1] for k in ks]
m,h=ci(dz);mv,hv=ci(dv)
print('paired d win %+.1f±%.1f  dVP %+.2f±%.2f'%(100*m,100*h,mv,hv))
# P(improve): share of paired seeds where A's seat has more VP (ties half), bootstrap CI
w=[1.0 if x>0 else 0.5 if x==0 else 0.0 for x in dv]
random.seed(1);bs=sorted(sum(random.choices(w,k=len(w)))/len(w) for _ in range(2000))
print('P(improve) %.1f [%.1f,%.1f]'%(100*sum(w)/len(w),100*bs[50],100*bs[1949]))
