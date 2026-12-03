import pandas as pd, numpy as np, itertools, os, pickle, warnings; warnings.filterwarnings('ignore')
import ml2
ml2.X=pd.read_pickle('X2.pkl').replace([np.inf,-np.inf],np.nan)
from ml2 import wf, position, G, c
X=ml2.X; TR=[k for k in X if k.startswith('T_')]; BT=[k for k in X if k.startswith('B_')]
P_=G['price']; F=G['flow']; K=G['korea']; D=G['deriv']; TM=G['time']
SUB={'pt':P_+TR,'ptb':P_+TR+BT,'ptbf':P_+TR+BT+F,'ptbk':P_+TR+BT+K,'ptbfk':P_+TR+BT+F+K+TM,'full':list(X.columns),'t_only':TR,'tb':TR+BT,'p_old':P_,'pfk_old':P_+F+K+TM}
os.makedirs('pc2',exist_ok=True); cfgs={}
for (s,cols),h in itertools.product(SUB.items(),[24,72,168]):
    p=wf(h,cols,start='2021-01-01',cache=f'pc2/{s}_{h}.pkl')
    for sm,(a,b) in itertools.product([1,12],[(0.7,0.4),(0.8,0.5),(0.9,0.5)]):
        ps=p.rolling(sm).mean() if sm>1 else p; cfgs[(s,h,sm,a,b)]=position(ps.dropna(),a,b)
    print('done',s,h,flush=True)
P=pd.DataFrame(cfgs).fillna(0); pickle.dump(P,open('pool2.pkl','wb'))
