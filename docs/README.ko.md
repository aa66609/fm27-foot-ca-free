# FM27 Foot-Free CA (`v1.2.1`)

[English](../README.md) · [繁體中文](README.zh-TW.md) · [简体中文](README.zh-CN.md) · **한국어** · [日本語](README.ja.md)

하나의 DLL에 검증된 빌드 프로필 4개가 내장되어 있어 **Football Manager 27의 Steam 버전과 Xbox PC Game Pass 버전** 모두에서 `27.2.1+2536568` 및 `27.2.0+2531741` 빌드를 완벽하게 지원합니다.

FM27 Foot-Free CA는 경량 오픈소스 BepInEx 6 네이티브 플러그인입니다. **양발(주발·약발) 능력치가 선수의 현재 능력치(CA) 비중을 차지하는 구조를 없애거나 완화**하면서도, **한발 스타 선수를 약화시키지 않고 세이브 파일의 CA를 직접 깎거나 덮어쓰지도 않습니다**. 두 가지 기본 모드를 내장해 게임을 재시작하지 않고도 약 1초 만에 핫 리로드로 전환할 수 있습니다.

![FM27 Foot-Free CA — 약발 CA 소모 제거](../assets/docs/banner-hero.png)

---

## 바닐라 FM27에서 양발 선수가 능력치 손해를 보는 이유

바닐라 FM27의 권장 현재 능력치(RCA) 계산과 월간 능력치 분배 구조에서는 약발 능력치가 CA 비중을 상당히 크게 차지합니다.

- **20/20 양발 스트라이커**는 약발만으로 대략 **34~39 CA** 분량을 소모해, 같은 CA의 한발 스트라이커보다 기술·정신·신체 능력치가 전반적으로 낮게 배분됩니다.
- 유망주에게 **약발 훈련**(바닐라 훈련 상한 `1 → 9`)을 시키면, 약발이 오르는 대신 다른 능력치가 월간 재분배 과정에서 조금씩 깎여 나갑니다.
- 주발이 `20` 미만인 선수는 바닐라 RCA 계산 내부의 `< 100` 이중 가중치 급락 구간에도 걸려 불필요한 손해를 봅니다.

**FM27 Foot-Free CA**는 검증된 **`F2-CliffSafe`** 알고리즘으로 네이티브 RCA 계산 함수와 월간 능력치 분배기를 후킹합니다(Steam `27.2.1`에서는 각각 `0x17B2850`과 `0x17BC710`, 다른 빌드는 아래 PE 지원 표 참조). 스택 섀도우 복사본에서 약발 CA 부담만 깔끔하게 덜어내므로 실제 주발·약발 수치나 포지션 숙련도는 전혀 건드리지 않으며, 확보된 여유분은 각 선수의 다음 월간 능력치 갱신일에 자연스럽게 재분배되어 올라갑니다.

---

## 모드 선택 (`foot_ca_free.cfg` 저장 후 약 1초 자동 핫 리로드)

| 모드 (`foot_ca_free.cfg`) | 적용 기준선 | 20/20 양발 스트라이커 확보 CA | 바닐라 `1→9` 약발 훈련 CA 면제 | 추천 대상 |
|---|---|---:|---|---|
| **`mode full`** *(완전 해제)* | `1/20` | 약 **34~39 CA** | **예 — 100% 면제** (다른 능력치 감소 없음) | 약발 CA 소모를 완전히 없애고, 유망주 약발 훈련도 능력치 손실 없이 진행하고 싶을 때 |
| **`mode mild`** *(부분 완화)* | `10/20` | 약 **16 CA** | 아니오 *(바닐라 훈련 상한은 `9/20`)* | 타고난 양발 선수의 과도한 CA 소모만 줄이고(주발 `< 20` 급락 구간도 해소) 전반적인 능력치 인플레이션은 억제하고 싶을 때 |
| **`mode custom N`** | `N/20` (`1..20`) | `N`에 따라 조정 | `N < 9`일 때 `N→9` 구간 면제 | 원하는 적용 기준선을 직접 지정하려는 경우 (`F2-CliffSafe` 동일 적용) |
| **`mode observe`** | 관측 전용 | `0` | — | 첫 설치 후 정상 작동·로그 확인용 (메모리 수정 0바이트, 호출 횟수만 기록) |
| **`mode off`** | 비활성화 | `0` | — | 플러그인을 삭제하지 않고 100% 바닐라 계산으로 잠시 되돌릴 때 |

### 적용 범위 (`scope`)

- **`scope global`** *(기본값)*: 플레이어 구단·AI 구단·앞으로 등장할 생성 선수까지 전 세계 모든 선수에게 공평하게 적용합니다(네이티브 RCA 호출부 29곳 전체).
- **`scope human_club`**: 현재 플레이어가 지휘 중인 구단의 현역 선수에게만 적용합니다(정식 계약·아마추어/기본 계약·임대 영입·입단 테스트·유스 입단 테스트·B팀 계약 등 6종 계약 모두 인식, 타 구단으로 임대 보낸 선수와 국가대표팀 제외). 월간 성장·포지션 훈련·능력치 분배는 모두 정상 적용되며, 게임 UI 및 인게임 에디터(IGE)의 RCA 미리보기(`get_property`)만 구단 계약 포인터가 없는 스택 복사본을 넘기기 때문에 안전하게 바닐라 RCA로 표시됩니다(UI 미리보기까지 맞추려면 `scope global`을 사용하세요).

---

## 내부 동작 흐름

```mermaid
flowchart LR
    A["game_plugin.dll (Steam 27.2.1 / 27.2.0 & XGP 27.2.1 / 27.2.0)"] --> B["멀티 빌드 PE (TS, SOI) + 빌드별 19B 프롤로그 검증"]
    B --> C["RCA 계산 훅 (0x17B2850 / 0x17B2410 / 0x165B3E0 / 0x165A1A0)"]
    B --> D["능력치 분배기 훅 (0x17BC710 / 0x17BC2D0 / 0x16660D0 / 0x1664E90)"]

    C --> E{"호출자 리턴 주소 필터"}
    E -->|"최적 포지션 / 포지션 훈련 추천 / 중상 CA 감소 (5곳)"| F["바닐라 실제 양발 RCA 그대로 전달"]
    E -->|"성장 / 능력치 분배 / UI 미리보기"| G["스택 섀도우 복사본 + F2-CliffSafe"]

    D --> H["실제 양발 기준으로 최적 포지션 먼저 확정"]
    H --> I["param_3=1 양발 고정 및 +0x1B8 임시 보정 보호"]
    I --> J["양발 제외 능력치 슬롯만 반영 (15..38, 41..68)"]

    K["foot_ca_free.cfg (약 1초 핫 리로드)"] -.-> C
    K -.-> D
```

---

## 설치 방법

1. FM27 설치 폴더(`fm.exe`가 있는 루트 폴더)에 **BepInEx 6 (Unity IL2CPP x64)**가 설치되어 있는지 확인합니다.
   - **Steam**: `<SteamLibrary>\steamapps\common\Football Manager 27\`
   - **Xbox PC Game Pass (XGP / Microsoft Store)**: 보통 `<드라이브>:\XboxGames\Football Manager 27\Content\` (`fm.exe` 위치 — 잠금 처리된 구형 `WindowsApps` 설치 경로에는 모드를 적용할 수 없습니다.)
2. [Releases](https://github.com/aa66609/fm27-foot-ca-free/releases)에서 원하는 패키지를 내려받습니다.
   - **올인원 합본** *(두 프리셋 모두 포함)*: `FM27FootCaFree-v1.2.1-all-in-one-win64.zip` — `1_Full_1of20` 또는 `2_Mild_10of20` 안의 `BepInEx` 폴더를 FM27 설치 폴더에 복사합니다.
   - **완전 해제 단품 (Full, `1/20`)**: `FM27FootCaFree-v1.2.1-full-1of20-win64.zip` — FM27 설치 폴더에 바로 압축을 풉니다.
   - **부분 완화 단품 (Mild, `10/20`)**: `FM27FootCaFree-v1.2.1-mild-10of20-win64.zip` — FM27 설치 폴더에 바로 압축을 풉니다.
   *(두 버전 모두 핵심 DLL과 `presets\` 템플릿은 완전히 같으며 기본 `foot_ca_free.cfg` 내용만 다릅니다.)*
3. 최종 폴더 구조가 아래와 같은지 확인합니다.
   ```text
   <FM27 설치 폴더>\BepInEx\plugins\FM27FootCaFree\
   ├── FM27FootCaFree.dll        # BepInEx 6 (.NET 6 IL2CPP) 로더
   ├── fm27_foot_ca_hook.dll     # x64 네이티브 Rust 훅
   ├── foot_ca_free.cfg          # 설정 파일 (저장 후 약 1초 자동 핫 리로드)
   └── presets\                  # full / mild / observe 기본 템플릿
   ```
4. 게임을 실행하고 세이브 파일을 불러옵니다. 기존 양발 선수의 능력치는 별도 에디트 없이 각 선수의 다음 월간 능력치 갱신일(게임 내 1~28일 이내)에 자연스럽게 재분배되어 올라갑니다.
   *(참고: `CA <= 99`인 유망주·하부리그 양발 선수에 한해 능력치가 아직 채워지기 전 첫 재분배가 이루어지는 한 달 동안 바닐라 `max_RCA + 1` 상한 때문에 CA 상승폭이 일시적으로 1포인트 줄어들 수 있으며, 그다음 달부터는 정상적으로 성장합니다. `CA >= 100` 선수는 영향을 받지 않습니다.)*

---

## `FM27FootCaFree.log`로 정상 작동 확인

게임을 실행해 하루를 진행하거나 선수 프로필을 연 뒤 `<FM27 설치 폴더>\BepInEx\plugins\FM27FootCaFree\FM27FootCaFree.log`를 확인합니다. 아래는 **FM27 27.2.0 (Steam)**에서 정상 작동했을 때 기록된 실제 로그입니다.

```text
[2026-12-12T02:03:35Z] [INFO] FM27 Foot-Free CA v1.1.0 native hook starting...
[2026-12-12T02:03:35Z] [INFO] Loaded foot_ca_free.cfg: mode=full scope=global
[2026-12-12T02:04:18Z] [INFO] Installed FM27 27.2.0 (Steam) Foot-Free CA v1.1.0 hooks on game_plugin.dll @ 0x7ff8c5650000: 0x17b2410 + 0x17bc2d0 (mode=full, scope=global)
[2026-12-12T02:05:14Z] [INFO] Active [0x17bc2d0]: alloc_hits=1 mode=full scope=global pos=0 ca=28 real_feet=(50,100) virt_feet=(5,100)
[2026-12-12T02:05:46Z] [INFO] Active [0x17b2410]: rca_hits=1 mode=full scope=global last_rca=77
```

> **Steam `27.2.1`**: 설치 로그에 `FM27 27.2.1 (Steam)`과 `0x17b2850 + 0x17bc710`이 표시되고 이후 `Active [0x17bc710]` / `Active [0x17b2850]`이 기록되는지 확인하세요.
>
> **Xbox PC Game Pass `27.2.1`**: 설치 로그에 `FM27 27.2.1 (Xbox Game Pass)`와 `0x165b3e0 + 0x16660d0`이 표시되고 이후 `Active [0x16660d0]` / `Active [0x165b3e0]`이 기록되는지 확인하세요.
>
> **Xbox PC Game Pass `27.2.0`**: XGP 환경에서는 `FM27 27.2.0 (Xbox Game Pass)`와 `0x165a1a0 + 0x1664e90` (`Active [0x1664e90]` / `Active [0x165a1a0]`)로 기록됩니다. XGP 첫 실행 시(Xbox Live / Gaming Services 로그인 또는 콜드 부팅 등) `game_plugin.dll` 로딩이 평소보다 느릴 수 있으며, 초기화 워커는 타임아웃 전까지 최대 **600초** 동안 대기합니다(60초 경과 시 안내 로그 1회 출력).

| 로그 상태 | 의미 및 조치 |
|---|---|
| `Installed ... hooks` 및 `Active` (분배기 / RCA):<br>Steam `27.2.1`: `0x17bc710` / `0x17b2850`<br>Steam `27.2.0`: `0x17bc2d0` / `0x17b2410`<br>XGP `27.2.1`: `0x16660d0` / `0x165b3e0`<br>XGP `27.2.0`: `0x1664e90` / `0x165a1a0` | 플러그인이 정상적으로 후킹되어 작동 중입니다. |
| `mode=off` 또는 `mode=observe` | `foot_ca_free.cfg`를 `mode full` 또는 `mode mild`로 수정해 저장하면 약 1초 뒤 바로 반영됩니다. |
| `Startup aborted due to config error` | `foot_ca_free.cfg` 문법 오류입니다. `presets\` 폴더의 기본 템플릿으로 덮어쓴 뒤 FM27을 재시작하세요. |
| PE 빌드 / 프롤로그 불일치 오류 | 게임 업데이트로 함수 위치가 바뀌어 튕김을 막기 위해 훅이 자동으로 비활성화되었습니다. Releases에서 최신 버전을 확인하세요. |
| `FM27FootCaFree.log`가 생성되지 않음 | BepInEx 6 (IL2CPP x64)가 플러그인을 불러오지 못했습니다. `<FM27 설치 폴더>\BepInEx\LogOutput.log`를 확인하세요. |

---

## 중요 안내: FMRTE 등 외부 에디터에서 "추천 CA"가 오히려 크게 올라가는 이유 (버그가 아닙니다!)

> [!IMPORTANT]
> **FMRTE 같은 외부 에디터로 선수를 확인했을 때 양발 선수의 "추천 CA"가 낮아지지 않고 오히려 실제 CA보다 `+20~35` 높게 표시된다면, 이는 버그가 아니라 플러그인이 정상적으로 능력치를 끌어올렸다는 확실한 증거입니다!**

**FMRTE** 같은 외부 에디터는 메모리에서 선수의 현재 능력치와 실제 양발 수치만 읽어 온 뒤 **외부 에디터 자체 바닐라 공식**으로 추천 CA를 계산하므로, 게임 내부의 후킹된 RCA 함수(Steam `27.2.1`: `0x17B2850`, Steam `27.2.0`: `0x17B2410`, XGP `27.2.1`: `0x165B3E0`, XGP `27.2.0`: `0x165A1A0`)를 전혀 거치지 않습니다. 후킹된 추천 CA를 직접 보여 주는 것은 **게임 내장 인게임 에디터(IGE, `scope global`)**뿐입니다.

| 확인 도구 | 월간 능력치 재분배 전 (새 세이브 1일 차) | 능력치 재분배 완료 후 (면제 효과 반영!) |
|---|---|---|
| **게임 내장 IGE (`scope global`)**<br>*(게임 내부 후킹된 RCA 사용)* | **추천 CA `<` CA** *(약발 면제로 확보된 여유분 표시)* | **추천 CA `≈` CA** *(확보된 여유분이 실제 능력치로 전환됨)* |
| **외부 에디터 (FMRTE 등)**<br>*(외부 자체 바닐라 공식 사용)* | **추천 CA `≈` CA** *(아직 능력치가 재분배되지 않음)* | **추천 CA `>` CA (`+20~35` 상승 — 정상, 버그 아님!)** |

- **실제 예시 (`mode full`)**: `CA 165`, `18/20` 양발 공격형 미드필더가 분배기 훅을 거치면 **세이브 CA는 `165` 그대로, 실제 양발도 `18/20` 그대로** 유지되면서 약 `+28 CA` 분량의 실제 능력치가 추가로 배분됩니다(바닐라 기준 `~193 CA`급 능력치). FMRTE는 이렇게 높아진 능력치에 바닐라 `18/20` 양발 페널티까지 다시 더해 계산하므로 **`추천 CA ≈ 193`**으로 표시됩니다. 즉, 올라간 `+28`이 바로 플러그인이 무료로 열어 준 능력치입니다.
- **첫날에 일부 양발 선수만 변하고 나머지는 `추천 CA ≈ CA`로 보이는 이유**: 새 세이브 생성 시 DB 초기화 과정에서 재조정이 필요한 일부 선수만 첫날 바로 분배기를 거치며, 이미 균형이 잡힌 나머지 양발 선수들은 **게임 내 약 1개월(1~28일)**을 진행해 각자의 월간 갱신일이 지나면 자연스럽게 능력치가 상승하고 FMRTE 추천 CA 역시 CA보다 크게 올라갑니다.

---

## 안전성 및 타 모드 호환성

- **한발 스타 선수·최적 포지션·이적 가치·중상 페널티 영향 없음**: `F2-CliffSafe` 알고리즘으로 바닐라의 한발 CA 보정 혜택을 그대로 유지하면서 주발 `< 20` 이중 가중치 급락 구간만 해소합니다. 또한 Win64 SEH 기반 호출자 리턴 주소 필터를 통해 빌드별 리턴 RVA 5곳에는 실제 양발 수치로 계산한 바닐라 RCA를 그대로 전달합니다. 아래 주소는 연간 최적 포지션(`best_pos`) 재계산, 포지션 훈련 추천, 중상으로 인한 영구 CA 감소 판정(3곳) 순입니다.
  - Steam `27.2.1`: `0x37C6547`, `0x1771632`, `0x2F93E65` / `0x2F93EBE` / `0x2F957A5`
  - Steam `27.2.0`: `0x37C61D7`, `0x17711F2`, `0x2F93AF5` / `0x2F93B4E` / `0x2F95435`
  - XGP `27.2.1`: `0x343FA12`, `0x16204AA`, `0x2CB88C8` / `0x2CB892D` / `0x2CBB2D9`
  - XGP `27.2.0`: `0x343E872`, `0x161F26A`, `0x2CB7728` / `0x2CB778D` / `0x2CBA139`
- **실제 양발 수치 변형 없음**: 분배기 훅(Steam `27.2.1`: `0x17BC710`, Steam `27.2.0`: `0x17BC2D0`, XGP `27.2.1`: `0x16660D0`, XGP `27.2.0`: `0x1664E90`)은 실제 양발 기준으로 최적 포지션(`+0x270`)을 먼저 확정한 뒤 네이티브 양발 조정을 잠그고(`param_3 = 1`, `step/20 == 0`), `player + 0x1B8`의 임시 양발 보정을 보호한 채 스택 섀도우 복사본에서 계산해 양발을 제외한 능력치 슬롯(`15..38`, `41..68`)만 되돌려 씁니다. 실제 주발·약발 수치와 포지션 숙련도는 절대 건드리지 않습니다.
- **세이브 파일 100% 안전·언제든 제거 가능**: `.fm` 세이브 파일 구조를 변경하지 않습니다. 플러그인 폴더를 언제든 삭제해도 세이브 파일이 정상적으로 불러와지며, 늘어난 능력치는 다음 월간 갱신 때 자연스럽게 바닐라 수준으로 되돌아옵니다.
- **주요 FM27 모드와 함께 사용 가능**:
  - **[FM27 Engine Tuner](https://github.com/aa66609/fm27-engine-tuner)**: 허용 범위를 넘는 능력치를 쓰거나 세이브 CA를 깎지 않으므로 Engine Tuner의 안전 잠금이나 스타 등급 기준을 건드리지 않습니다.
  - **실시간 에디터(`fm27-studio` 등)**: 충돌을 피하기 위해 RCA 계산 함수와 분배기 래퍼만 후킹하고 내부 분배기 코어는 건드리지 않습니다.
    - Steam `27.2.1`: `0x17B2850` + `0x17BC710` (`0x17B6480` 제외)
    - Steam `27.2.0`: `0x17B2410` + `0x17BC2D0` (`0x17B6040` 제외)
    - XGP `27.2.1`: `0x165B3E0` + `0x16660D0` (`0x165EEC0` 제외)
    - XGP `27.2.0`: `0x165A1A0` + `0x1664E90` (`0x165DC80` 제외)
  - **UI 스킨(`Jonukas Skin Enhanced` 등)**: 의존성이나 단축키 충돌이 없습니다.
- **엄격한 멀티 빌드 버전 검증**: `game_plugin.dll`의 PE `(TimeDateStamp, SizeOfImage)`가 검증된 플랫폼 빌드 프로필과 일치하고, **빌드별** 두 함수의 19바이트 프롤로그가 모두 일치할 때만 훅을 설치합니다. 게임 업데이트나 미지원 빌드에서는 충돌을 막기 위해 자동으로 비활성화됩니다.

| 플랫폼 및 게임 빌드 | PE `TimeDateStamp` | PE `SizeOfImage` | 네이티브 훅 (RCA + 분배기) | 검증된 빌드 프로필 |
|---|---|---|---|---|
| **Steam (`27.2.1+2536568`)** | `0x6B1BD38E` | `0x188FF000` | `0x17B2850` + `0x17BC710` | 빌드별 19B 프롤로그, 패스스루 5곳, `scope.rs` RVA 14개 |
| **Xbox PC Game Pass (`27.2.1+2536568`)** | `0x6B1BD113` | `0x178F4000` | `0x165B3E0` + `0x16660D0` | 빌드별 19B 프롤로그, 검증된 XGP 패스스루 5곳, 검증된 XGP `scope.rs` RVA 14개 |
| **Steam (`27.2.0+2531741`)** | `0x6B132166` | `0x17FCC000` | `0x17B2410` + `0x17BC2D0` | 빌드별 19B 프롤로그, 패스스루 5곳, `scope.rs` RVA 14개 |
| **Xbox PC Game Pass (`27.2.0+2531741`)** | `0x6B1323E5` | `0x17587000` | `0x165A1A0` + `0x1664E90` | 빌드별 19B 프롤로그, 검증된 XGP 패스스루 5곳, 검증된 XGP `scope.rs` RVA 14개 |

---

## 저장소 구조

```text
fm27-foot-ca-free/
├── Cargo.toml                         # 2개 크레이트 Cargo 워크스페이스
├── LICENSE                            # MIT 라이선스
├── README.md                          # 영문 기본 문서
├── docs/
│   ├── README.zh-TW.md                # 번체 중국어 문서
│   ├── README.zh-CN.md                # 간체 중국어 문서
│   ├── README.ko.md                   # 한국어 문서
│   └── README.ja.md                   # 일본어 문서
├── crates/
│   ├── core/                          # fm27-foot-ca-core: 설정 파서, F2-CliffSafe 수식 코어 및 Steam/XGP 프로필(src/profiles.rs)
│   └── native-hook/                   # fm27-foot-ca-hook (cdylib -> fm27_foot_ca_hook.dll)
├── plugin/                            # .NET 6 C# BepInEx 6 (IL2CPP) 로더 (-> FM27FootCaFree.dll)
├── presets/                           # 내장 full / mild / observe 설정 템플릿
├── assets/docs/                       # 문서 배너 및 FMScout 커버 이미지
├── scripts/build-release.ps1          # 릴리스 빌드, 3종 ZIP 패키징 및 SHA-256 생성
└── .github/workflows/release.yml      # GitHub Actions CI 및 자동 릴리스 워크플로
```

## 소스에서 빌드하기

Windows x64 환경, Rust 1.88+(`x86_64-pc-windows-msvc`, Edition 2024), `.NET 6+ SDK`(또는 Visual Studio Roslyn `csc.exe` + FM27 BepInEx 6 참조 라이브러리)가 필요합니다.

```powershell
cargo test --workspace
powershell -ExecutionPolicy Bypass -File .\scripts\build-release.ps1
```

빌드 결과물은 `dist/`에 생성됩니다.
- `dist/FM27FootCaFree-v1.2.1-full-1of20-win64.zip`
- `dist/FM27FootCaFree-v1.2.1-mild-10of20-win64.zip`
- `dist/FM27FootCaFree-v1.2.1-all-in-one-win64.zip`
- `dist/SHA256SUMS.txt`

## 라이선스 및 면책 조항

**[MIT License](../LICENSE)**로 배포됩니다 (`Copyright (c) 2026 FM27 Foot-Free CA Contributors`).

> FM27 Foot-Free CA는 독립적으로 제작된 비공식 오픈소스 팬 프로젝트이며, Sports Interactive Limited 또는 SEGA와 제휴·후원·승인 관계가 없습니다. *Football Manager*는 Sports Interactive Limited / SEGA의 상표입니다. 이 저장소에는 직접 작성한 소스 코드만 포함되어 있으며, 게임 바이너리·게임 코드·독점 게임 데이터는 일절 포함하지 않습니다.
