# FM27 Foot-Free CA（雙足免佔 CA，`v1.2.1`）

[English](../README.md) · **繁體中文** · [简体中文](README.zh-CN.md) · [한국어](README.ko.md) · [日本語](README.ja.md)

同一套 DLL 內建 4 組已驗證的設定檔，完整支援 **Football Manager 27 的 Steam 與 Xbox PC Game Pass 版**，兩個平台均支援 `27.2.1+2536568` 與 `27.2.0+2531741`。

FM27 Foot-Free CA 是一款輕量開源的 BepInEx 6 原生插件：可免除或大幅降低**左右腳能力對球員當前能力（CA）屬性預算的佔用**，同時**絕不削弱單腳球星**、**不主動扣減或直接改寫存檔 CA**，並內建**雙版本**供玩家隨時熱重載切換，無需重開遊戲。

![FM27 雙足免佔 CA — 左右腳不佔當前能力](../assets/docs/banner-hero.png)

---

## 為什麼原版 FM27 的雙足球員這麼「虧屬性」

在原版 FM27 的推薦當前能力（RCA）計算與月度屬性分配邏輯中，逆足（弱腳）能力會吃掉一大塊 CA 預算：

- 一名 **20/20 雙足前鋒**，光是逆足就要被扣掉大約 **34～39 點 CA** 的屬性空間——同等 CA 下，他的技術、精神與身體面板往往比單腳前鋒矮上一截。
- 給小牛安排**逆足訓練**（原版訓練上限為 `1 → 9`）時，逆足每漲一點，遊戲就會在後續月度分配裡悄悄壓低其他屬性來「還債」。
- 慣用腳不滿 `20`（內部值 `< 100`）的球員，在原版 RCA 計算中還會撞上雙倍加權斷崖。

**FM27 Foot-Free CA** 採用經實測驗證的 **`F2-CliffSafe`** 演算法，掛鉤原生 RCA 計算函式與月度屬性分配器（Steam `27.2.1` 分別為 `0x17B2850` 與 `0x17BC710`，其他版本見下方 PE 支援表）：全程在堆疊上的影子副本中免除逆足 CA 稅，不動真實左右腳與位置熟練度，球員屬性會在各自下一次月度更新日自然補漲。

---

## 雙版本與模式選擇（修改 `foot_ca_free.cfg` 約 1 秒自動熱重載）

| 版本 / `mode` | 逆足計費上限 | 20/20 雙足前鋒釋放空間 | 原版 `1→9` 練逆足是否免費？ | 適合玩家 |
|---|---|---:|---|---|
| **`mode full`**（徹底免腳版） | `1/20` | 約 **34～39 CA** | **是 — 100% 免費**（完全不扣其他屬性） | 想要左右腳徹底 0 成本、小牛練逆足完全免費 |
| **`mode mild`**（溫和減稅版） | `10/20` | 約 **16 CA** | 否 *(原版逆足訓練上限為 `9/20`)* | 替天生雙足怪免掉額外雙足稅（並消除慣用腳 `< 20` 的原版斷崖），維持寫實數值不膨脹 |
| **`mode custom N`** | `N/20`（`1..20`） | 隨 `N` 自訂 | 當 `N < 9` 時 `N→9` 免費 | 進階自訂計費上限（同樣受 `F2-CliffSafe` 斷崖保護） |
| **`mode observe`** | 僅觀測 | `0` | — | 首次安裝驗證日誌（零修改，僅記錄命中次數） |
| **`mode off`** | 停用 | `0` | — | 暫時關閉，100% 恢復純原版計算，無需移除插件 |

### 作用範圍（`scope`）

- **`scope global`**（預設推薦）：全世界公平生效（玩家俱樂部 + AI 俱樂部 + 未來隨機人），涵蓋全部 29 處原生 RCA 呼叫點（其中 5 處敏感邏輯按安全規則透傳原版）。
- **`scope human_club`**：僅對玩家主教練目前執教俱樂部的現役陣容生效（辨識正式合約、業餘／基礎合約、租入、試訓、青年試訓、B 隊共 6 類合約；排除外租球員與國家隊）。月度成長、位置訓練與屬性分配皆正常套用免腳規則；僅遊戲介面／內建核武（IGE）的 RCA 預覽查詢（`get_property`）因傳入的堆疊副本不含俱樂部合約指標，會安全回退顯示原版 RCA（若希望介面預覽一併同步，維持 `scope global` 即可）。

---

## 底層運作機制

```mermaid
flowchart LR
    A["game_plugin.dll (Steam 27.2.1 / 27.2.0 & XGP 27.2.1 / 27.2.0)"] --> B["多平台 PE (TS, SOI) + 逐版本 19B 入口驗證"]
    B --> C["RCA 計算掛鉤 (0x17B2850 / 0x17B2410 / 0x165B3E0 / 0x165A1A0)"]
    B --> D["屬性分配器掛鉤 (0x17BC710 / 0x17BC2D0 / 0x16660D0 / 0x1664E90)"]

    C --> E{"呼叫方返回位址過濾"}
    E -->|"最佳位置 / 位置訓練推薦 / 重傷降 CA (5 處)"| F["直接回傳原版真實雙腳 RCA"]
    E -->|"日常成長 / 屬性分配 / 介面預覽"| G["堆疊影子副本 + F2-CliffSafe"]

    D --> H["先以真實雙腳預先解析最佳位置"]
    H --> I["鎖定 param_3=1 並保護 +0x1B8 雙腳臨時修正"]
    I --> J["僅寫回非雙腳屬性槽位 (15..38, 41..68)"]

    K["foot_ca_free.cfg (約 1 秒熱重載)"] -.-> C
    K -.-> D
```

---

## 安裝與使用

1. 確認 FM27 遊戲根目錄（即 `fm.exe` 所在資料夾）已安裝 **BepInEx 6 (Unity IL2CPP x64)**：
   - **Steam**：`<SteamLibrary>\steamapps\common\Football Manager 27\`
   - **Xbox PC Game Pass（XGP / Microsoft Store）**：通常為 `<磁碟機>:\XboxGames\Football Manager 27\Content\`（即 `fm.exe` 所在位置；早期受鎖定的 `WindowsApps` 安裝路徑無法載入 Mod）。
2. 前往 [Releases](https://github.com/aa66609/fm27-foot-ca-free/releases) 依需求下載對應壓縮包：
   - **雙版本合集包**（內含兩套預設）：`FM27FootCaFree-v1.2.1-all-in-one-win64.zip` — 開啟 `1_Full_1of20`（徹底免腳）或 `2_Mild_10of20`（溫和減稅），將裡面的 `BepInEx` 資料夾複製到 FM27 根目錄。
   - **徹底免腳版單包（`1/20`）**：`FM27FootCaFree-v1.2.1-full-1of20-win64.zip` — 直接解壓縮到 FM27 根目錄。
   - **溫和減稅版單包（`10/20`）**：`FM27FootCaFree-v1.2.1-mild-10of20-win64.zip` — 直接解壓縮到 FM27 根目錄。
   *（兩個版本的核心 DLL 完全相同，也都附帶 `presets\` 裡的全部範本，僅預設的 `foot_ca_free.cfg` 不同。）*
3. 確認最終目錄結構如下：
   ```text
   <FM27 遊戲根目錄>\BepInEx\plugins\FM27FootCaFree\
   ├── FM27FootCaFree.dll        # BepInEx 6 (.NET 6 IL2CPP) 載入器
   ├── fm27_foot_ca_hook.dll     # x64 原生 Rust 掛鉤程式庫
   ├── foot_ca_free.cfg          # 設定檔（修改並儲存後約 1 秒自動熱重載）
   └── presets\                  # 內建 full / mild / observe 預設範本
   ```
4. 啟動遊戲並載入存檔即可。既有雙足球員的屬性會在各自下一次月度更新日（遊戲內 1～28 天內）自然補漲，全程無需手動編輯，也不會改寫既有存檔 CA。
   *（邊界情況說明：僅限 `CA <= 99` 的年輕或低級別成長期雙足球員，在屬性剛開始補漲的首個重平衡月份，原版 `max_RCA + 1` 上限可能會讓當月正成長暫時少漲 1 點，補漲完成後隔月即恢復正常；`CA >= 100` 的球員完全不受影響。）*

---

## 查看 `FM27FootCaFree.log` 確認載入成功

進入遊戲並推進一天或開啟任意球員屬性頁後，打開 `<FM27 遊戲根目錄>\BepInEx\plugins\FM27FootCaFree\FM27FootCaFree.log`。以下是 **FM27 27.2.0 (Steam)** 正常運作時的實際紀錄：

```text
[2026-12-12T02:03:35Z] [INFO] FM27 Foot-Free CA v1.1.0 native hook starting...
[2026-12-12T02:03:35Z] [INFO] Loaded foot_ca_free.cfg: mode=full scope=global
[2026-12-12T02:04:18Z] [INFO] Installed FM27 27.2.0 (Steam) Foot-Free CA v1.1.0 hooks on game_plugin.dll @ 0x7ff8c5650000: 0x17b2410 + 0x17bc2d0 (mode=full, scope=global)
[2026-12-12T02:05:14Z] [INFO] Active [0x17bc2d0]: alloc_hits=1 mode=full scope=global pos=0 ca=28 real_feet=(50,100) virt_feet=(5,100)
[2026-12-12T02:05:46Z] [INFO] Active [0x17b2410]: rca_hits=1 mode=full scope=global last_rca=77
```

> **Steam `27.2.1`**：安裝紀錄應顯示 `FM27 27.2.1 (Steam)` 與 `0x17b2850 + 0x17bc710`，接著會看到 `Active [0x17bc710]` / `Active [0x17b2850]`。
>
> **Xbox PC Game Pass `27.2.1`**：安裝紀錄應顯示 `FM27 27.2.1 (Xbox Game Pass)` 與 `0x165b3e0 + 0x16660d0`，接著會看到 `Active [0x16660d0]` / `Active [0x165b3e0]`。
>
> **Xbox PC Game Pass `27.2.0`**：安裝紀錄應顯示 `FM27 27.2.0 (Xbox Game Pass)` 與 `0x165a1a0 + 0x1664e90`（對應 `Active [0x1664e90]` / `Active [0x165a1a0]`）。若 XGP 首次啟動因 Xbox Live / Gaming Services 登入或冷啟動而較慢，掛鉤背景執行緒最多會等待 **600 秒**（等待滿 60 秒時會寫入一則提示訊息）才會逾時。

| 日誌內容 | 含義與處理方式 |
|---|---|
| 出現 `Installed ... hooks` 與 `Active`（分配器 / RCA）：<br>Steam `27.2.1`：`0x17bc710` / `0x17b2850`<br>Steam `27.2.0`：`0x17bc2d0` / `0x17b2410`<br>XGP `27.2.1`：`0x16660d0` / `0x165b3e0`<br>XGP `27.2.0`：`0x1664e90` / `0x165a1a0` | 插件掛鉤成功且已正常運作。 |
| 顯示 `mode=off` 或 `mode=observe` | 開啟 `foot_ca_free.cfg` 改為 `mode full` 或 `mode mild`，儲存後約 1 秒即熱重載生效。 |
| `Startup aborted due to config error` | `foot_ca_free.cfg` 存在語法錯誤，從 `presets\` 複製一份範本覆蓋後重開遊戲即可。 |
| PE 指紋或入口位元組驗證不符 | 遊戲版本已更新導致函式偏移變動，插件已自動安全停用避免閃退，待發佈適配版本後更新即可。 |
| 完全沒有產生 `FM27FootCaFree.log` | BepInEx 6 (IL2CPP x64) 未載入插件，請檢查 `<FM27 遊戲根目錄>\BepInEx\LogOutput.log`。 |

---

## 重要提醒：為什麼 FMRTE 等外部修改器顯示「推薦 CA 反而暴漲」？（這不是 BUG！）

> [!IMPORTANT]
> **如果你用 FMRTE 等外部修改器檢視球員，看到雙足球員的「推薦 CA」不但沒降，反而比實際 CA 高出 20～35 點，這絕非 BUG——恰恰是雙足免佔 CA 已真實生效的直接證據！**

像 **FMRTE** 這類外部修改器只會從記憶體讀取球員的原始屬性與真實左右腳，再用**修改器自身寫死的原版公式**計算「推薦 CA」，**不會經過遊戲本體被掛鉤的原生 RCA 函式**（Steam `27.2.1`：`0x17B2850`；Steam `27.2.0`：`0x17B2410`；XGP `27.2.1`：`0x165B3E0`；XGP `27.2.0`：`0x165A1A0`）。只有**遊戲自帶的內建核武（IGE，且須 `scope global`）**才會讀取掛鉤後的免腳推薦 CA：

| 檢視工具 | 屬性還沒輪到月度補漲前（剛開檔第 1 天） | 屬性已補漲完成後（免雙足稅已生效！） |
|---|---|---|
| **遊戲內建核武（IGE，`scope global`）**<br>*（走遊戲本體掛鉤後的公式）* | **推薦 CA `<` CA** *（顯示已空出的雙足 CA 預算）* | **推薦 CA `≈` CA** *（空出預算已轉成實際屬性）* |
| **外部修改器（FMRTE 等）**<br>*（外部自算原版公式，不走掛鉤）* | **推薦 CA `≈` CA** *（屬性尚未重新分配）* | **推薦 CA `>` CA 約 `+20～35`（正常現象，非 BUG！）** |

- **實際案例（`mode full`）**：以一名 `18/20` 雙足、`CA 165` 的進攻中場為例。當屬性分配器掛鉤跑過後，他的**存檔 CA 維持 165 不變、真實左右腳維持 18/20 不變**，但面板已經實打實多獲得相當於 `+28 CA` 的真實屬性（等於原版 `~193 CA` 才養得出的數值）。FMRTE 讀到這份已補漲的新面板，又用原版公式疊加上 `18/20` 的雙足稅，於是顯示 **`推薦 CA ≈ 193`**（高出 CA 28 點）——多出來的那 28 點，正好就是插件免費釋放給球員的真實屬性！
- **為什麼剛開檔時只有部分雙足球員變高，其他人還是「推薦 CA ≈ CA」？**：開新檔初始化時，只有資料庫中需要立即重平衡或補齊隨機屬性的球員會第 1 天就進入分配器；其餘初始面板已平衡的雙足球員，會在推進 **約 1 個月（遊戲內 1～28 天內）** 輪到各自月度更新日後自然補漲，屆時在 FMRTE 裡看到他們的推薦 CA 也會跟著大幅高於 CA。

---

## 安全性與 Mod 共存保證

- **零誤傷單腳球星、位置排名、轉會身價與重傷機制**：採用 `F2-CliffSafe` 演算法（保留原版單腳折扣，同時消除慣用腳 `< 20` 的原版雙倍加權斷崖），並透過 Win64 SEH 返回位址過濾，在每個版本的 5 處返回 RVA 保留原版以真實雙腳計算的 RCA。以下依序為年度最佳位置（`best_pos`）重算、位置訓練推薦，以及重傷永久降 CA 的三處位址：
  - Steam `27.2.1`：`0x37C6547`、`0x1771632`、`0x2F93E65` / `0x2F93EBE` / `0x2F957A5`
  - Steam `27.2.0`：`0x37C61D7`、`0x17711F2`、`0x2F93AF5` / `0x2F93B4E` / `0x2F95435`
  - XGP `27.2.1`：`0x343FA12`、`0x16204AA`、`0x2CB88C8` / `0x2CB892D` / `0x2CBB2D9`
  - XGP `27.2.0`：`0x343E872`、`0x161F26A`、`0x2CB7728` / `0x2CB778D` / `0x2CBA139`
- **鎖腳零漂移**：屬性分配器掛鉤（Steam `27.2.1`：`0x17BC710`；Steam `27.2.0`：`0x17BC2D0`；XGP `27.2.1`：`0x16660D0`；XGP `27.2.0`：`0x1664E90`）會先以真實雙腳預先解析最佳位置（`+0x270`），強制鎖定原生雙腳微調（`param_3 = 1`，即 `step/20 == 0`），並保護 `player + 0x1B8` 的雙腳臨時修正；全程在堆疊上的影子副本執行，最後僅寫回非雙腳屬性槽位（`15..38` 與 `41..68`），絕不覆寫球員真實左右腳與位置熟練度。
- **100% 存檔安全、隨時可移除**：完全不修改 `.fm` 存檔結構；日後隨時刪除插件資料夾，存檔照常載入不閃退，多出的屬性會在下一次月度更新自然回落至原版平衡值。
- **與其他熱門 FM27 插件完全共存**：
  - **[FM27 Engine Tuner](https://github.com/aa66609/fm27-engine-tuner)**：不寫入越界屬性、不扣減存檔 CA，絕不觸發 Engine Tuner 的安全鎖定或球星分檔降級。
  - **即時修改器（如 `fm27-studio`）**：為避免掛鉤衝突，僅掛鉤 RCA 計算函式與分配器外層函式，不碰內層分配器核心：
    - Steam `27.2.1`：`0x17B2850` + `0x17BC710`（避開 `0x17B6480`）
    - Steam `27.2.0`：`0x17B2410` + `0x17BC2D0`（避開 `0x17B6040`）
    - XGP `27.2.1`：`0x165B3E0` + `0x16660D0`（避開 `0x165EEC0`）
    - XGP `27.2.0`：`0x165A1A0` + `0x1664E90`（避開 `0x165DC80`）
  - **介面皮膚（如 `Jonukas Skin Enhanced`）**：零相依性、零快捷鍵衝突。
- **嚴格多版本把關**：僅在 `game_plugin.dll` 的 PE `(TimeDateStamp, SizeOfImage)` 符合已驗證的平台設定檔，**且**兩處逐版本 19 位元組函式入口完全相符時才會注入掛鉤；遊戲大版本更新或遇到未知版本時會自動安全停用，防止閃退：

| 平台與遊戲版本 | PE `TimeDateStamp` | PE `SizeOfImage` | 原生掛鉤（RCA + 分配器） | 已驗證設定檔內容 |
|---|---|---|---|---|
| **Steam (`27.2.1+2536568`)** | `0x6B1BD38E` | `0x188FF000` | `0x17B2850` + `0x17BC710` | 逐版本 19B 入口、5 處透傳位點、14 組 `scope.rs` RVA |
| **Xbox PC Game Pass (`27.2.1+2536568`)** | `0x6B1BD113` | `0x178F4000` | `0x165B3E0` + `0x16660D0` | 逐版本 19B 入口、5 處已驗證 XGP 透傳位點、14 組已驗證 XGP `scope.rs` RVA |
| **Steam (`27.2.0+2531741`)** | `0x6B132166` | `0x17FCC000` | `0x17B2410` + `0x17BC2D0` | 逐版本 19B 入口、5 處透傳位點、14 組 `scope.rs` RVA |
| **Xbox PC Game Pass (`27.2.0+2531741`)** | `0x6B1323E5` | `0x17587000` | `0x165A1A0` + `0x1664E90` | 逐版本 19B 入口、5 處已驗證 XGP 透傳位點、14 組已驗證 XGP `scope.rs` RVA |

---

## 專案目錄結構

```text
fm27-foot-ca-free/
├── Cargo.toml                         # Rust 雙成員 Cargo 工作區
├── LICENSE                            # MIT 授權條款
├── README.md                          # 英文主文件（預設）
├── docs/
│   ├── README.zh-TW.md                # 繁體中文
│   ├── README.zh-CN.md                # 简体中文
│   ├── README.ko.md                   # 韓文
│   └── README.ja.md                   # 日文
├── crates/
│   ├── core/                          # fm27-foot-ca-core：設定解析、F2-CliffSafe 數學核心與 Steam/XGP 設定檔（src/profiles.rs）
│   └── native-hook/                   # fm27-foot-ca-hook (cdylib -> fm27_foot_ca_hook.dll)
├── plugin/                            # .NET 6 C# BepInEx 6 (IL2CPP) 載入器 (-> FM27FootCaFree.dll)
├── presets/                           # 內建 full / mild / observe 設定範本
├── assets/docs/                       # 文件橫幅與封面素材
├── scripts/build-release.ps1          # 發佈建置、三包打包與 SHA-256 產生腳本
└── .github/workflows/release.yml      # GitHub Actions CI 與自動發佈流程
```

## 從原始碼建置

需要 Windows x64 環境、Rust 1.88+（`x86_64-pc-windows-msvc`，Edition 2024），以及 `.NET 6+ SDK`（或 Visual Studio Roslyn `csc.exe` 搭配 FM27 BepInEx 6 參考組件）：

```powershell
cargo test --workspace
powershell -ExecutionPolicy Bypass -File .\scripts\build-release.ps1
```

建置產物會輸出至 `dist/`：
- `dist/FM27FootCaFree-v1.2.1-full-1of20-win64.zip`
- `dist/FM27FootCaFree-v1.2.1-mild-10of20-win64.zip`
- `dist/FM27FootCaFree-v1.2.1-all-in-one-win64.zip`
- `dist/SHA256SUMS.txt`

## 授權與免責聲明

採用 [MIT License](../LICENSE) 授權，`Copyright (c) 2026 FM27 Foot-Free CA Contributors`。

> 本專案為獨立開發的非官方玩家開源專案，與 Sports Interactive Limited 或 SEGA 無任何關聯、合作、贊助或背書關係。*Football Manager* 為 Sports Interactive Limited / SEGA 之商標。本倉庫僅包含原創原始碼，不含任何遊戲執行檔、遊戲程式碼或專有資料。
