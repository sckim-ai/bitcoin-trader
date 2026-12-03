# Upbit 접속 경로 고정 (고정 IP 프록시)

## 왜 필요한가

Upbit API 키에는 **허용 IP**를 등록해야 하고, Upbit는 요청이 **실제로 나간 공인 IP**를 그 목록과 대조한다.
트레이딩 PC가 모바일/유동 IP 회선이면 IP가 수시로 바뀌어 등록값이 무효가 되고, 모든 인증 호출이
`401 no_authorization_ip`로 거부된다.

이때 증상이 고약하다 — 시뮬레이션 신호는 정상적으로 계속 뜨는데 실제 체결만 멈춘다.
`real_reconcile_step`이 잔고 조회에서 401로 조기 리턴하면서 그 아래 주문 실행 코드가 통째로 스킵되기 때문이다.

**해결**: 고정 IP를 가진 VPS를 프록시로 두고 Upbit 트래픽만 그쪽으로 내보낸다.
Upbit에는 VPS IP 하나만 등록하면 되고, PC의 IP가 어떻게 바뀌든 무관해진다.

```
[트레이딩 PC]  --(유동 IP)-->  [VPS 프록시 : 고정 IP]  -->  [Upbit]
                                        ↑
                          이 IP만 Upbit 허용 IP에 등록
```

---

## 1. VPS 준비

고정 공인 IP를 주는 곳이면 어디든 된다. 한국 리전을 쓰면 지연이 2~5ms 수준이라 무시할 수 있다.

| 제공자 | 비용 | 비고 |
|--------|------|------|
| Oracle Cloud | **무료** (Always Free) | 고정 공인 IP 포함. 추천. 단 리전은 **가입 시 정해진 홈 리전 고정** |
| AWS Lightsail (서울) | $5/월 | Static IP 무료 첨부 |
| Vultr / Linode (도쿄) | $5/월 | 지연 +30ms |

### Oracle Cloud 상세 절차

> **홈 리전 주의**: Always Free 리소스는 **가입 시 정해진 홈 리전에서만** 만들 수 있고 나중에 변경 불가.
> 도쿄 리전이라도 Upbit까지 왕복 30~40ms라 캔들 단위 전략에는 영향 없음.

1. 콘솔 홈 → **Build → Compute → Create a VM instance**
2. **Name**: `upbit-proxy`
3. **Image and shape → Change shape** → Shape series **AMD** → **`VM.Standard.E2.1.Micro`**
   - "Always Free-eligible" 라벨 확인
   - Ampere(A1.Flex)는 스펙이 좋지만 무료 티어 수요 때문에 `Out of host capacity` 에러가 상시 발생.
     프록시는 1/8 OCPU·1GB로 충분하므로 E2.1.Micro가 확실하다
4. **Change image** → `Oracle Linux 9` (기본값) 또는 `Canonical Ubuntu 22.04`
   - 아래 설치 절차는 **Oracle Linux 9 기준**. Ubuntu를 골랐다면 `dnf`→`apt`, `opc`→`ubuntu`,
     `firewall-cmd`→`iptables`로 바꿔 읽을 것
5. **Networking** → `Assign a public IPv4 address` 체크 확인 (꺼지면 외부 접속 불가)
6. **Add SSH keys** → `Generate a key pair for me` → **Save private key** 다운로드 (분실 시 접속 불가)
7. **Create** → 2~3분 후 `RUNNING` → **Public IP address** 복사

### "Estimated cost"에 $2~3/월이 뜨는 이유

인스턴스 생성 화면의 **Estimated cost** 가 부트 볼륨 몫으로 $2~3/월을 표시하는데, **실제 청구는 $0**이다.
콘솔의 비용 추정기가 Always Free 할당량을 차감하지 않고 정가를 그대로 계산하는 알려진 표시 문제다
([Oracle 커뮤니티 다수 보고](https://community.oracle.com/customerconnect/discussion/711645/why-ami-showing-an-estimated-charged-to-create-a-boot-volume-on-the-free-tier)).

Always Free에는 테넌시 전체 기준 **블록 스토리지 200GB**가 포함되고 **부트 볼륨도 여기에 포함**된다.
기본 부트 볼륨 **46.6GB**는 한도 안에 완전히 들어간다 (E2.1.Micro 2대 = 93.2GB로도 여유).

추정기 대신 아래를 확인할 것:

1. Shape 옆에 **"Always Free-eligible"** 라벨이 있는가
2. 부트 볼륨이 **기본 46.6GB**인가 — Storage 화면의 체크박스는 전부 손대지 말 것.
   `Specify a custom boot volume size`를 열면 최소가 50GB라 오히려 커지고, VPU(성능 단위)를 올리면 과금된다.
   암호화도 기본 상태로 이미 Oracle 관리 키가 적용되어 있다
3. 생성 하루 뒤 **Billing & Cost Management → Cost Analysis** 에서 실제 청구액이 $0인가 ← 유일한 확실한 검증

> 계정을 Pay As You Go로 업그레이드한 경우에도 Always Free **한도 안**은 계속 무료지만,
> 한도를 넘는 순간부터 실제 과금된다.

### 공인 IP를 Reserved로 전환 (필수)

기본값 **Ephemeral**은 인스턴스 정지/재시작 시 IP가 바뀐다 — 고정 IP가 목적이므로 반드시 전환한다.

인스턴스 상세 → **Resources → Attached VNICs** → VNIC 클릭 → **IPv4 Addresses** →
우측 `⋮` → **Edit** → Public IP Type을 **Reserved public IP** → **Reserve a new public IP** → Update

## 2. 프록시 설치 (tinyproxy)

생성된 인스턴스에 SSH 접속한다. **기본 계정은 이미지에 따라 다르다** — Oracle Linux는 `opc`, Ubuntu는 `ubuntu`:

```bash
ssh -i <다운로드한_private_key> opc@<VPS_IP>
```

**Oracle Linux 9** — tinyproxy는 기본 저장소에 없고 EPEL에 있다.

> ⚠️ **E2.1.Micro(메모리 ~500MB)에서는 `dnf install`이 OOM으로 죽는다.**
> EPEL은 패키지가 1만 개가 넘어 메타데이터만으로 메모리를 소진한다
> (`dmesg | grep oom-kill` 로 확인 가능). 아래 3가지를 먼저 적용할 것:

```bash
# 1) 기본 실행 중인 PCP 모니터링 데몬 중지 (프록시 용도엔 불필요)
sudo systemctl disable --now pmlogger pmcd pmproxy

# 2) 스왑 2GB 추가
sudo dd if=/dev/zero of=/swapfile2 bs=1M count=2048 status=none
sudo chmod 600 /swapfile2 && sudo mkswap /swapfile2 && sudo swapon /swapfile2
echo "/swapfile2 none swap sw 0 0" | sudo tee -a /etc/fstab

# 3) EPEL 저장소 등록 후, 설치 시 그 저장소 하나만 로드
sudo dnf install -y oracle-epel-release-el9
sudo dnf --disablerepo="*" --enablerepo="ol9_developer_EPEL" install -y tinyproxy
```

**Ubuntu 22.04**:

```bash
sudo apt update && sudo apt install -y tinyproxy
```

`/etc/tinyproxy/tinyproxy.conf` 편집 (`sudo vi /etc/tinyproxy/tinyproxy.conf`):

```conf
User tinyproxy
Group tinyproxy
Port 3128
Listen 0.0.0.0
Timeout 600
LogLevel Info
MaxClients 100

# 인증 필수 — PC가 유동 IP라서 접속 허용을 IP로 제한할 수 없다.
# 따라서 Allow는 열어두고 BasicAuth로 막는다.
BasicAuth bot <강력한_비밀번호>

# HTTPS CONNECT 허용 포트를 443으로 한정
ConnectPort 443

# 기본 Allow 규칙은 주석 처리 (localhost/사설망만 허용하는 기본값이라 외부 접속이 막힌다)
# Allow 127.0.0.1
```

> ⚠️ `Allow`를 모두 주석 처리하면 전 세계에서 접속 시도가 가능해진다.
> **BasicAuth 비밀번호를 반드시 길고 무작위로** 설정할 것:
> ```bash
> openssl rand -base64 24
> ```

> ⚠️ **`PidFile` 지시자를 넣지 말 것.** EL9 패키지의 systemd 유닛은 `Type=exec` + `tinyproxy -d`
> (포그라운드)로 돌아가 systemd가 프로세스를 직접 추적한다. PID 파일은 불필요하고,
> `/run/tinyproxy/` 디렉터리가 없어 `Could not create PID file` 로 **기동이 실패한다**.
>
> `StartServers` / `MinSpareServers` / `MaxSpareServers` 도 tinyproxy 1.11에서 제거되어
> `obsolete config item` 경고만 낸다 — 넣지 말 것.

```bash
sudo systemctl enable --now tinyproxy
systemctl is-active tinyproxy     # active 확인
sudo ss -tlnp | grep 3128         # 0.0.0.0:3128 리스닝 확인

# 서버 내부에서 먼저 검증 (방화벽과 무관하게 프록시 자체가 동작하는지)
curl -s -x http://bot:<비밀번호>@127.0.0.1:3128 https://api.ipify.org
```

## 3. 방화벽 — 2중 구조

OCI는 방화벽이 **두 겹**이다. 하나만 열면 연결이 안 되는데 증상이 단순 타임아웃이라 원인 파악이 어렵다.

1. **VCN Security List** — 클라우드 네트워크 레벨
2. **인스턴스 내부 iptables** — OCI Ubuntu 이미지는 22번 외 전부 차단하는 규칙을 기본 탑재

**VCN 쪽**: Networking → Virtual Cloud Networks → 해당 VCN → Security Lists →
Default Security List → **Add Ingress Rules**
- Source CIDR `0.0.0.0/0` / IP Protocol `TCP` / Destination Port Range `3128`

**인스턴스 쪽** (SSH 접속 후) — 이미지마다 방화벽 구현이 다르다.

**Oracle Linux 9** (firewalld):

```bash
sudo firewall-cmd --permanent --add-port=3128/tcp
sudo firewall-cmd --reload
sudo firewall-cmd --list-ports   # 3128/tcp 확인
```

**Ubuntu** (iptables):

```bash
sudo iptables -I INPUT 6 -m state --state NEW -p tcp --dport 3128 -j ACCEPT
sudo netfilter-persistent save
```

> ⚠️ Ubuntu에서 **`ufw enable`을 쓰지 말 것.** OCI Ubuntu 이미지는 ufw가 비활성 상태이고
> 실제 필터링은 iptables가 담당한다. 22번 허용 없이 ufw를 켜면 SSH가 끊겨 다시 들어갈 수 없다.

## 4. 동작 확인 (PC에서)

```bash
curl -x http://bot:<비밀번호>@<VPS_IP>:3128 https://api.ipify.org
```

VPS의 공인 IP가 출력되면 성공이다. PC의 IP가 나오면 프록시를 안 탄 것이다.

아무것도 안 나오면 포트 도달성부터 끊어서 본다 (Windows PowerShell):

```powershell
Test-NetConnection -ComputerName <VPS_IP> -Port 22    # SSH — 기본 Security List에 이미 열려 있음
Test-NetConnection -ComputerName <VPS_IP> -Port 3128  # 프록시
```

**22는 True인데 3128만 False** 라면 VCN Security List에 인그레스 규칙이 빠진 것이다(3장 참조).
인스턴스 내부 방화벽만 열고 VCN 쪽을 빠뜨리면 패킷이 경계에서 조용히 버려져 증상이 단순 타임아웃으로만 보인다.

---

## 5. 앱에 등록

**Settings → Upbit 접속 경로 (고정 IP)**

1. 프록시 주소에 `http://bot:<비밀번호>@<VPS_IP>:3128` 입력
2. **연결 확인 후 저장** 클릭
   - 저장 전에 실제로 그 프록시를 통해 나가보고, **성공했을 때만** 저장한다.
     연결에 실패하면 저장되지 않는다 — 프록시가 안 물린 채로 "설정했다"고 착각하는 상황을 막기 위함.
   - 성공하면 프록시를 거쳐 나간 공인 IP를 알려준다.
3. 그 IP를 **Upbit → 마이페이지 → Open API 관리 → 허용 IP**에 등록
4. 카드의 "현재 Upbit가 보는 IP"가 VPS IP로 바뀌었는지 확인

**해제**하면 직결 연결로 돌아간다.

### 저장 위치

프록시 URL은 비밀번호를 포함하므로 API 키와 동일하게 **OS 보안 저장소**에 보관된다
(Windows 자격 증명 관리자 / macOS 키체인 / Linux Secret Service).
서비스명 `bitcoin-trader`, 항목명 `upbit_proxy_url`.

환경변수 `UPBIT_PROXY`도 폴백으로 지원한다 (키링에 값이 없을 때만 사용).

---

## 적용 범위

프록시가 설정되면 **모든 Upbit 트래픽**이 경유한다 — 인증 호출(잔고/주문)뿐 아니라
시세·캔들 조회까지 포함. 공개 API는 허용 IP와 무관하지만, 경로를 나누면 코드만 복잡해지고
자체 VPS라 레이트리밋 문제도 없어서 일괄 적용한다.

`get_public_ip`(IP 배지)도 같은 경로를 타므로, 배지에 표시되는 값이 곧 Upbit에 등록할 값이다.

## 장애 시 동작

| 상황 | 동작 |
|------|------|
| 프록시 미설정 | 직결 연결 (기존과 동일) |
| 저장된 URL 형식 오류 | 로그에 `[ERROR] Upbit 프록시 설정을 사용할 수 없어 직결로 연결합니다` 기록 후 직결 폴백 |
| VPS 다운 | Upbit 호출이 연결 실패로 에러 — 401과 달리 로그에 명확히 남는다 |
| VPS 일시 정지 (메모리 고갈 등) | 요청당 **15초 타임아웃**(`UPBIT_REQUEST_TIMEOUT`)으로 에러 처리 → 세션 신호 칸 `api error`, 다음 사이클에 자동 복구 |

타임아웃이 없으면(reqwest 기본값) 멈춘 프록시를 무한 대기한다. 실거래 세션은 **순차 처리**되므로
한 세션이 걸리면 뒤의 모든 세션이 함께 멈춘다 — 15초 상한은 그걸 막기 위한 것이다.
타임아웃 난 주문이 실제로는 체결됐더라도, 다음 사이클이 **실제 잔고로 포지션을 재판정**하므로 재매수하지 않는다.

## VPS 메모리 관리 (E2.1.Micro)

가용 메모리가 ~500MB라 백그라운드 작업 하나로도 스왑 폭주 → tinyproxy가 수십 분 멈출 수 있다.
실제 발생 사례: `dnf-makecache.timer`가 수 시간마다 메타데이터를 갱신하다 OOM Kill, 15분 평균 부하 9.2,
저널 기록이 1시간 넘게 지연됨. 그 사이 앱의 IP 배지는 "확인 실패"를 표시했다.

설치 직후 적용할 것:

```bash
sudo systemctl disable --now dnf-makecache.timer   # 주기적 메타데이터 갱신 중지 (필수)
```

보안 업데이트는 필요할 때 수동으로: `sudo dnf update --security`
(스왑 2GB가 있어야 완주한다 — 2장 참조)

그래도 부족하면 OCI 에이전트(`oci-wlp`, `gomon`, `runcommand`, `agent`, `updater` — 합계 ~95MB)를 끌 수 있다.
대신 콘솔의 모니터링 그래프와 Run Command를 못 쓰게 된다:

```bash
sudo systemctl disable --now oracle-cloud-agent oracle-cloud-agent-updater
```

진단 명령:

```bash
uptime                                   # load average — 1코어라 1.0 넘으면 과부하
sudo dmesg -T | grep -i oom-kill | tail  # OOM 발생 시각과 원인 프로세스
ps -eo rss,comm --sort=-rss | head       # 메모리 점유 상위
```

VPS가 죽으면 거래가 멈추므로, 프록시는 **단일 장애점**이 된다.
장기적으로는 앱 자체를 VPS로 옮기는 편이 낫다 (PC 전원/네트워크 의존도 함께 제거).

## 관련 파일

- [api/upbit.rs](../src-tauri/src/api/upbit.rs) — 프록시 로드/저장, `http_client_builder()`
- [commands/upbit_keys.rs](../src-tauri/src/commands/upbit_keys.rs) — `save_proxy_url`, `get_proxy_status`, `get_public_ip`
- [pages/SettingsPage.tsx](../src/pages/SettingsPage.tsx) — 설정 UI
