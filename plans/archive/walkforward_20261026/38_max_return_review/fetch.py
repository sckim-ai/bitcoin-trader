import requests, time, json, os, pandas as pd
S=requests.Session()
mk=[m['market'] for m in S.get('https://api.upbit.com/v1/market/all').json() if m['market'].startswith('KRW-')]
print(len(mk),'KRW markets')
os.makedirs('d',exist_ok=True)
for i,m in enumerate(mk):
    f=f'd/{m}.pkl'
    if os.path.exists(f): continue
    rows=[]; to=None
    while True:
        prm={'market':m,'count':200}
        if to: prm['to']=to
        for _ in range(5):
            r=S.get('https://api.upbit.com/v1/candles/days',params=prm)
            if r.status_code==200: break
            time.sleep(1)
        else: raise SystemExit(f'fail {m} {r.status_code}')
        j=r.json()
        if not j: break
        rows+=j; to=j[-1]['candle_date_time_utc']+'Z'
        time.sleep(0.11)
        if len(j)<200 or j[-1]['candle_date_time_utc']<'2019-06': break
    d=pd.DataFrame(rows)[['candle_date_time_utc','opening_price','high_price','low_price','trade_price','candle_acc_trade_price']]
    d.columns=['ts','open','high','low','close','value']; d['ts']=pd.to_datetime(d['ts']); d=d.drop_duplicates('ts').set_index('ts').sort_index()
    d.to_pickle(f)
    if i%20==0: print(i,m,len(d),flush=True)
print('done')
