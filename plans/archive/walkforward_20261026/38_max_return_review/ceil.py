import pandas as pd, numpy as np
e=pd.read_pickle('eth_h.pkl')['close']
def oracle(cl,cost=0.001):
    # DP over log wealth: states out/in
    lr=np.log(cl.values[1:]/cl.values[:-1]); c=np.log(1-cost)
    out,inn=0.0,c; n=0
    for r in lr:
        no=max(out,inn+c); ni=max(inn+r,out+c+r)
        out,inn=no,ni
    return (np.exp(max(out,inn+c))-1)*100
rows=[]
for y in range(2020,2027):
    h=e[str(y)]
    row={'year':y,'hold%':(h.iloc[-1]/h.iloc[0]-1)*100}
    for name,rule in [('1h','1h'),('4h','4h'),('1D','1D'),('1W','1W')]:
        row[f'oracle {name}']=oracle(h.resample(rule).last().dropna())
    rows.append(row)
print(pd.DataFrame(rows).round(0).to_string(index=False))
