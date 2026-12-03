# V5 설계변수 진단 (운용 2022-07 ~ 2026-09, 17 fold × 2회)

이득 = θ*(최적화 값) 대비 다른 값을 썼을 때 로그수익이 얼마나 낮아지나(%p 근사). IS 이득 ≈ 0 → 무의미, 운용 이득 ≤ 0 → 과적합.

| 변형 | IS 이득 | 운용 이득 (3개월) | 운용 t | 반복 간 위치 차이 |
|---|---|---|---|---|
| [그룹] v3_sell_fixed_sl RSI 적응 제거 | +24.3 | +2.11 | +1.95 |  |
| v3_sell_fixed_sl_lo | +51.7 | +2.02 | +1.64 | 0.13 |
| [그룹] v3_buy_price_drop RSI 적응 제거 | +16.4 | +1.71 | +1.27 |  |
| v3_buy_decay_pow | +19.4 | +1.06 | +1.05 | 0.24 |
| [그룹] v3_buy_volume RSI 적응 제거 | +78.5 | +0.86 | +0.58 |  |
| [그룹] v3_buy_decay pow=1 | +27.6 | +0.86 | +0.82 |  |
| [그룹] v3_buy_decay RSI 적응 제거 | +14.9 | +0.71 | +1.41 |  |
| [그룹] v3_urgent_buy_volume RSI 적응 제거 | +100.0 | +0.65 | +0.42 |  |
| [그룹] v5_buy_psy_hour pow=1 | +14.1 | +0.64 | +1.41 |  |
| v3_sell_fixed_sl_hi | +24.8 | +0.61 | +0.66 | 0.26 |
| v3_sell_max_hold_lo | +62.1 | +0.60 | +0.47 | 0.38 |
| v3_sell_decay_pow | +6.0 | +0.56 | +1.66 | 0.33 |
| v3_buy_decay_hi | +20.5 | +0.53 | +0.77 | 0.29 |
| [그룹] v3_urgent_buy_volume pow=1 | +47.2 | +0.53 | +0.56 |  |
| [그룹] v3_sell_decay pow=1 | +7.8 | +0.46 | +1.41 |  |
| [그룹] v3_buy_price_drop pow=1 | +9.0 | +0.44 | +0.85 |  |
| [그룹] v5_sell_psy_day RSI 적응 제거 | +7.0 | +0.39 | +1.40 |  |
| [그룹] v3_sell_fixed_sl pow=1 | +17.1 | +0.38 | +0.44 |  |
| [그룹] v3_sell_stop_loss pow=1 | +3.9 | +0.35 | +1.28 |  |
| v5_sell_psy_hour_hi | +6.8 | +0.34 | +1.83 | 0.26 |
| v3_buy_price_drop_hi | +59.3 | +0.30 | +0.25 | 0.17 |
| [그룹] v3_sell_stop_loss RSI 적응 제거 | +8.9 | +0.24 | +1.33 |  |
| v3_sell_stop_loss_lo | +5.8 | +0.19 | +0.98 | 0.22 |
| [그룹] v5_sell_psy_hour RSI 적응 제거 | +1.6 | +0.16 | +0.95 |  |
| v3_sell_profit_pow | +4.9 | +0.16 | +1.04 | 0.19 |
| v3_buy_price_drop_pow | +6.4 | +0.15 | +0.56 | 0.23 |
| [그룹] v3_sell_decay RSI 적응 제거 | +9.4 | +0.14 | +0.68 |  |
| [그룹] v3_sell_profit RSI 적응 제거 | +9.2 | +0.13 | +0.43 |  |
| v5_sell_psy_hour_pow | +2.9 | +0.13 | +1.79 | 0.31 |
| [그룹] v5_sell_psy_hour pow=1 | +4.4 | +0.12 | +1.00 |  |
| [그룹] v5_buy_psy_hour RSI 적응 제거 | +4.2 | +0.11 | +0.37 |  |
| v5_sell_psy_hour_lo | +10.3 | +0.11 | +0.54 | 0.26 |
| [그룹] v3_sell_volume RSI 적응 제거 | +49.3 | +0.09 | +0.04 |  |
| v3_sell_fixed_sl_pow | +13.3 | +0.07 | +0.18 | 0.21 |
| v5_buy_psy_hour_hi | +15.7 | +0.07 | +0.11 | 0.36 |
| v5_sell_psy_day_lo | +17.5 | +0.06 | +0.06 | 0.29 |
| v3_sell_stop_loss_pow | +5.5 | +0.05 | +0.48 | 0.29 |
| v3_buy_wait_lo | +0.0 | +0.00 | +0.00 | 0.36 |
| v3_buy_wait_hi | +0.0 | +0.00 | +0.00 | 0.30 |
| v3_buy_wait_pow | +0.0 | +0.00 | +0.00 | 0.24 |
| [그룹] v3_buy_wait RSI 적응 제거 | +0.0 | +0.00 | +0.00 |  |
| [그룹] v3_buy_wait pow=1 | +0.0 | +0.00 | +0.00 |  |
| v3_sell_profit_hi | +8.4 | -0.01 | -0.10 | 0.25 |
| v5_buy_psy_hour_pow | +12.2 | -0.02 | -0.03 | 0.37 |
| [그룹] v3_sell_profit pow=1 | +8.7 | -0.04 | -0.15 |  |
| v3_sell_max_hold_pow | +34.9 | -0.04 | -0.05 | 0.32 |
| v3_sell_decay_hi | +13.0 | -0.04 | -0.10 | 0.27 |
| v3_buy_volume_hi | +54.4 | -0.07 | -0.06 | 0.36 |
| [그룹] v3_sell_max_hold pow=1 | +36.2 | -0.10 | -0.07 |  |
| v5_sell_psy_day_hi | +6.3 | -0.12 | -0.40 | 0.40 |
| [그룹] v3_buy_volume pow=1 | +66.2 | -0.20 | -0.12 |  |
| v3_sell_profit_lo | +19.4 | -0.21 | -0.86 | 0.32 |
| v3_sell_stop_loss_hi | +7.2 | -0.23 | -0.56 | 0.23 |
| [그룹] v5_buy_psy_day pow=1 | +20.0 | -0.33 | -0.47 |  |
| [그룹] v5_buy_psy_day RSI 적응 제거 | +13.2 | -0.33 | -0.99 |  |
| [그룹] v3_sell_max_hold RSI 적응 제거 | +52.2 | -0.35 | -0.15 |  |
| v5_sell_psy_day_pow | +4.5 | -0.47 | -1.15 | 0.23 |
| [그룹] v5_sell_psy_day pow=1 | +2.5 | -0.47 | -0.76 |  |
| v3_sell_decay_lo | +19.1 | -0.54 | -0.46 | 0.33 |
| v3_buy_decay_lo | +62.8 | -0.54 | -0.50 | 0.22 |
| v3_urgent_buy_volume_pow | +45.4 | -0.57 | -0.77 | 0.32 |
| v3_urgent_buy_volume_hi | +106.4 | -0.61 | -0.28 | 0.19 |
| v3_urgent_buy_volume_lo | +87.8 | -0.68 | -0.52 | 0.13 |
| v5_buy_psy_hour_lo | +30.5 | -0.78 | -0.76 | 0.27 |
| v3_buy_volume_pow | +48.2 | -1.00 | -0.89 | 0.24 |
| v3_buy_price_drop_lo | +72.4 | -1.06 | -1.18 | 0.17 |
| v5_buy_psy_day_hi | +23.8 | -1.15 | -0.79 | 0.34 |
| v3_min_hold_bars | +39.4 | -1.16 | -1.53 | 0.21 |
| v3_buy_volume_lo | +115.0 | -1.30 | -0.58 | 0.10 |
| v5_buy_psy_day_lo | +38.8 | -1.37 | -0.98 | 0.24 |
| v3_sell_volume_hi | +27.1 | -1.40 | -1.16 | 0.27 |
| v5_buy_psy_day_pow | +23.7 | -1.48 | -0.88 | 0.32 |
| v3_sell_max_hold_hi | +53.4 | -1.85 | -1.18 | 0.31 |
| v3_sell_volume_pow | +26.1 | -2.13 | -1.90 | 0.29 |
| [전체] 모든 pow=1 | +145.3 | -2.84 | -0.92 |  |
| [전체] 모든 RSI 적응 제거 | +193.3 | -4.58 | -1.27 |  |
| [그룹] v3_sell_volume pow=1 | +43.1 | -5.30 | -1.76 |  |
| v3_sell_volume_lo | +57.2 | -5.82 | -1.92 | 0.28 |
