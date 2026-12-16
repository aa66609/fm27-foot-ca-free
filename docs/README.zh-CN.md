# FM27 Foot-Free CA（双足免占 CA，`v1.2.1`）

[English](../README.md) · [繁體中文](README.zh-TW.md) · **简体中文** · [한국어](README.ko.md) · [日本語](README.ja.md)

同一套 DLL 内置 4 组已验证的构建配置，完整支持 **Football Manager 27 的 Steam 和 Xbox PC Game Pass 版**，两个平台均支持 `27.2.1+2536568` 和 `27.2.0+2531741`。

FM27 Foot-Free CA 是一款轻量级开源 BepInEx 6 原生插件：让**左右脚能力不再占用球员的当前能力（CA）属性预算**，同时**绝不削弱单脚球星**、**不主动扣减也不直接改写存档 CA**，并内置**双版本**供玩家随时热重载切换。

![FM27 双足免占 CA — 左右脚不占当前能力](../assets/docs/banner-zh-cn.png)

---

## 为什么原版 FM27 的双足球员这么“亏属性”

在原版 FM27 的推荐能力（RCA）计算与月度属性分配逻辑中，逆足能力会吃掉一大块 CA 预算：

- 一名 **20/20 双足前锋**，光是逆足就要吃掉大约 **34～39 点 CA** 的属性空间——同等 CA 下，他的技术、精神、身体面板往往比单脚前锋矮上一截。
- 给小牛安排**逆足训练**（原版训练上限为 `1 → 9`）时，逆足每涨一点，其他属性就会在后续月度分配里被悄悄压低“还债”。
- 惯用脚不满 `20`（内部值 `< 100`）的球员，在原版 RCA 计算中还会撞上双倍加权断崖。

**FM27 Foot-Free CA** 通过经实测验证的 **`F2-CliffSafe`** 算法，拦截原生 RCA 计算函数与属性分配器（Steam `27.2.1` 分别为 `0x17B2850` 和 `0x17BC710`，其他版本见下方 PE 支持表）：全程在栈上影子副本中免除逆足 CA 税，绝不改动球员真实的左右脚与位置熟练度，属性会在各自下一次月度更新日自动自然补涨。

---

## 双版本选择（修改 `foot_ca_free.cfg` 约 1 秒自动热重载）

| 版本 / `mode` | 逆足计费上限 | 20/20 双足前锋释放空间 | 原版 `1→9` 练逆足是否免费？ | 适合玩家 |
|---|---|---:|---|---|
| **`mode full`**（彻底免脚版） | `1/20` | 约 **34～39 CA** | **是 — 100% 免费**（完全不扣其他属性） | 想要左右脚彻底不占 CA、放心给小牛练逆足 |
| **`mode mild`**（温和减税版） | `10/20` | 约 **16 CA** | 否 *(原版逆足训练上限为 `9/20`)* | 为天生双足球员免除 `11～20` 档额外双足税（并消除惯用脚 `< 20` 的原版断崖），面板保持写实不膨胀 |
| **`mode custom N`** | `N/20`（`1..20`） | 随 `N` 自定义 | 当 `N < 9` 时 `N→9` 区间免费 | 进阶自定义逆足计费上限（同样启用 `F2-CliffSafe` 断崖保护） |
| **`mode observe`** | 仅观测 | `0` | — | 首次安装验证日志（0 修改，仅记录 Hook 命中次数） |
| **`mode off`** | 停用 | `0` | — | 临时关闭，100% 恢复纯原版计算，无需卸载 |

### 作用范围（`scope`）

- **`scope global`**（默认推荐）：全世界公平生效（玩家俱乐部 + AI 俱乐部 + 未来随机人），覆盖全部 29 处原生 RCA 调用点（含界面预览；其中 5 处敏感逻辑按安全规则自动透传原版）。
- **`scope human_club`**：仅对主教练当前执教俱乐部的现役阵容生效（完整识别正式合同、基础/业余合同、租入、试训、青年试训、B队全部 6 类合同；排除外租球员与国家队，主教练赋闲或仅执教国家队时不生效）。月度成长、位置训练与属性分配均正常应用免脚规则；仅游戏界面/内置核武（IGE）的 RCA 预览查询（`get_property`）因传入栈副本不含俱乐部合同指针，会安全回退显示原版 RCA（若想连界面预览也同步，请保持 `scope global`）。

---

## 底层运行机制

```mermaid
flowchart LR
    A["game_plugin.dll (Steam 27.2.1 / 27.2.0 & XGP 27.2.1 / 27.2.0)"] --> B["多平台 PE (TS, SOI) + 逐版本 19B 入口校验"]
    B --> C["RCA 计算 Hook (0x17B2850 / 0x17B2410 / 0x165B3E0 / 0x165A1A0)"]
    B --> D["属性分配器 Hook (0x17BC710 / 0x17BC2D0 / 0x16660D0 / 0x1664E90)"]

    C --> E{"调用方返回地址过滤"}
    E -->|"最佳位置 / 位置训练推荐 / 重伤降 CA (5 处)"| F["透传原版真实双脚 RCA"]
    E -->|"日常成长 / 属性分配 / 评估与预览"| G["栈上影子副本 + F2-CliffSafe"]

    D --> H["先用真实双脚预解析最佳位置 (+0x270)"]
    H --> I["锁定 param_3=1 并保护 +0x1B8 双脚临时修正"]
    I --> J["仅写回非双脚属性槽位 (15..38, 41..68)"]

    K["foot_ca_free.cfg (约 1 秒热重载)"] -.-> C
    K -.-> D
```

---

## 安装与使用

1. 确认 FM27 游戏根目录（即 `fm.exe` 所在目录）已安装 **BepInEx 6 (Unity IL2CPP x64)**：
   - **Steam**：`<SteamLibrary>\steamapps\common\Football Manager 27\`
   - **Xbox PC Game Pass（XGP / Microsoft Store）**：通常为 `<盘符>:\XboxGames\Football Manager 27\Content\`（即 `fm.exe` 所在目录；早期锁定的 `WindowsApps` 安装路径无法安装 Mod）。
2. 前往 [Releases](https://github.com/aa66609/fm27-foot-ca-free/releases) 按需下载对应压缩包：
   - **双版本合集包**（内含两套预设）：`FM27FootCaFree-v1.2.1-all-in-one-win64.zip` — 打开 `1_Full_1of20`（彻底免脚）或 `2_Mild_10of20`（温和减税），将里面的 `BepInEx` 文件夹复制到 FM27 根目录。
   - **彻底免脚版单包（`1/20`）**：`FM27FootCaFree-v1.2.1-full-1of20-win64.zip` — 直接解压到 FM27 根目录。
   - **温和减税版单包（`10/20`）**：`FM27FootCaFree-v1.2.1-mild-10of20-win64.zip` — 直接解压到 FM27 根目录。
   *（两版核心 DLL 完全一致，且都自带 `presets\` 全部预设模板，仅默认 `foot_ca_free.cfg` 不同。）*
3. 确认最终目录结构如下：
   ```text
   <FM27 游戏根目录>\BepInEx\plugins\FM27FootCaFree\
   ├── FM27FootCaFree.dll        # BepInEx 6 (.NET 6 IL2CPP) 加载器
   ├── fm27_foot_ca_hook.dll     # x64 原生 Rust Hook 库
   ├── foot_ca_free.cfg          # 配置文件（修改保存约 1 秒自动热重载）
   └── presets\                  # 内置 full / mild / observe 模板
   ```
4. 启动游戏载入存档即可。存档中已有的双足球员，属性会在各自下一次月度更新日（游戏内 1～28 天内）自动自然补涨，全程不改写存档中已有的 CA。
   *（补充说明：仅限 `CA <= 99` 的年轻/低级别成长期双足球员，在属性尚未补涨完成的首个平衡月，受原版 `max_RCA + 1` 上限影响，月度正向成长可能会暂时少涨 1 点，补涨完成后次月即恢复正常；`CA >= 100` 球员不受此影响。）*

---

## 查看日志确认加载成功（`FM27FootCaFree.log`）

进入游戏并推进一天或查看球员属性页后，打开 `<FM27 游戏根目录>\BepInEx\plugins\FM27FootCaFree\FM27FootCaFree.log`。以下是 **FM27 27.2.0 (Steam)** 正常运行时的实际日志：

```text
[2026-12-12T02:03:35Z] [INFO] FM27 Foot-Free CA v1.1.0 native hook starting...
[2026-12-12T02:03:35Z] [INFO] Loaded foot_ca_free.cfg: mode=full scope=global
[2026-12-12T02:04:18Z] [INFO] Installed FM27 27.2.0 (Steam) Foot-Free CA v1.1.0 hooks on game_plugin.dll @ 0x7ff8c5650000: 0x17b2410 + 0x17bc2d0 (mode=full, scope=global)
[2026-12-12T02:05:14Z] [INFO] Active [0x17bc2d0]: alloc_hits=1 mode=full scope=global pos=0 ca=28 real_feet=(50,100) virt_feet=(5,100)
[2026-12-12T02:05:46Z] [INFO] Active [0x17b2410]: rca_hits=1 mode=full scope=global last_rca=77
```

> **Steam `27.2.1`**：安装日志应显示 `FM27 27.2.1 (Steam)` 和 `0x17b2850 + 0x17bc710`，随后会看到 `Active [0x17bc710]` / `Active [0x17b2850]`。
>
> **Xbox PC Game Pass `27.2.1`**：安装日志应显示 `FM27 27.2.1 (Xbox Game Pass)` 和 `0x165b3e0 + 0x16660d0`，随后会看到 `Active [0x16660d0]` / `Active [0x165b3e0]`。
>
> **Xbox PC Game Pass `27.2.0`**：安装日志应显示 `FM27 27.2.0 (Xbox Game Pass)` 与 `0x165a1a0 + 0x1664e90`（对应 `Active [0x1664e90]` / `Active [0x165a1a0]`）。如果 XGP 首次启动因 Xbox Live / Gaming Services 登录或冷启动较慢，初始化线程最长会等待 **600 秒**（等待满 60 秒时会输出一条提示日志）才会超时。

| 日志现象 | 含义与处理方式 |
|---|---|
| 出现 `Installed ... hooks` 和 `Active`（分配器 / RCA）：<br>Steam `27.2.1`：`0x17bc710` / `0x17b2850`<br>Steam `27.2.0`：`0x17bc2d0` / `0x17b2410`<br>XGP `27.2.1`：`0x16660d0` / `0x165b3e0`<br>XGP `27.2.0`：`0x1664e90` / `0x165a1a0` | 插件 Hook 安装成功且已正常运行。 |
| 显示 `mode=off` 或 `mode=observe` | 打开 `foot_ca_free.cfg` 改为 `mode full` 或 `mode mild`，保存后约 1 秒自动热重载生效。 |
| `Startup aborted due to config error` | `foot_ca_free.cfg` 存在语法错误，从 `presets\` 复制一份模板覆盖后重启游戏即可。 |
| `unsupported game_plugin.dll build` 或入口字节校验不匹配 | 游戏版本更新导致函数偏移变化，插件已自动安全停用防闪退，等待适配更新即可。 |
| 完全没有生成 `FM27FootCaFree.log` | BepInEx 6 (IL2CPP x64) 未加载插件，请检查 `<FM27 游戏根目录>\BepInEx\LogOutput.log`。 |

---

## 重要提醒：为什么 FMRTE 等外部修改器显示“推荐 CA 反而暴涨”？（这不是 BUG！）

> [!IMPORTANT]
> **如果你用 FMRTE 等外部修改器查看球员，发现双足球员的“推荐 CA”不但没降，反而比实际 CA 高出 20～35 点，这绝非 BUG——恰恰是双足免占 CA 已经真实生效的直接证明！**

像 **FMRTE** 这类外部修改器只从内存读取球员的当前属性与真实左右脚，再用**修改器自身写死的原版公式**计算“推荐 CA”，**完全不会经过游戏本体被 Hook 的原生 RCA 函数**（Steam `27.2.1`：`0x17B2850`；Steam `27.2.0`：`0x17B2410`；XGP `27.2.1`：`0x165B3E0`；XGP `27.2.0`：`0x165A1A0`）。只有**游戏自带的内置核武（IGE，且需 `scope global`）**才会读取 Hook 后的免脚推荐 CA：

| 查看工具 | 属性还没轮到月度补涨前（刚开档第 1 天） | 属性已补涨完成后（免双足税已生效！） |
|---|---|---|
| **游戏内置核武（IGE，`scope global`）**<br>*（走游戏本体 Hook 后的公式）* | **推荐 CA `<` CA** *（显示已释放的弱脚 CA 预算）* | **推荐 CA `≈` CA** *（释放的预算已转化为实际属性）* |
| **外部修改器（FMRTE 等）**<br>*（外部自算原版公式，不走 Hook）* | **推荐 CA `≈` CA** *（属性尚未重新分配）* | **推荐 CA `>` CA 约 `+20～35`（正常现象，非 BUG！）** |

- **实测案例（`mode full`）**：以一名 `18/20` 双足、`CA 165` 的进攻中场为例。经过属性分配器 Hook 重算后，他的**存档 CA 仍是 165、真实左右脚仍是 18/20**，但属性面板已经实打实多分配了约 `+28 CA` 的真实属性（相当于原版 `~193 CA` 才能养出的面板）。FMRTE 读到这份已经涨过的面板，又用原版公式把 `18/20` 双足税重新加了一遍，于是算出 **`推荐 CA ≈ 193`**（高出 CA 28 点）——高出来的这 28 点，正好就是插件免费帮他释放出来的属性收益！
- **为什么刚开档时只有部分双足球员变高，其他人仍是“推荐 CA ≈ CA”？**：开新档初始化时，只有数据库中需要立即重平衡或补齐随机属性的球员会第 1 天就进入分配器；其余初始面板已平衡的双足球员，只要推进 **约 1 个月（游戏内 1～28 天内）** 轮到各自月度更新日就会自然补涨，届时在 FMRTE 里看到他们的推荐 CA 也会随之明显高于 CA。

---

## 安全性与 Mod 共存保证

- **零误伤单脚球星、最佳位置、转会身价与重伤机制**：采用 `F2-CliffSafe` 算法（保留原版单脚折扣，同时消除惯用脚 `< 20` 的双倍加权断崖），并通过 Win64 SEH 返回地址过滤，在每个版本的 5 处返回 RVA 保留原版按真实双脚计算的 RCA。以下依次为年度最佳位置（`best_pos`）重算、位置训练推荐，以及重伤永久降 CA 的三处地址：
  - Steam `27.2.1`：`0x37C6547`、`0x1771632`、`0x2F93E65` / `0x2F93EBE` / `0x2F957A5`
  - Steam `27.2.0`：`0x37C61D7`、`0x17711F2`、`0x2F93AF5` / `0x2F93B4E` / `0x2F95435`
  - XGP `27.2.1`：`0x343FA12`、`0x16204AA`、`0x2CB88C8` / `0x2CB892D` / `0x2CBB2D9`
  - XGP `27.2.0`：`0x343E872`、`0x161F26A`、`0x2CB7728` / `0x2CB778D` / `0x2CBA139`
- **零漂移锁脚**：属性分配器 Hook（Steam `27.2.1`：`0x17BC710`；Steam `27.2.0`：`0x17BC2D0`；XGP `27.2.1`：`0x16660D0`；XGP `27.2.0`：`0x1664E90`）会先用真实双脚预解析最佳位置（`+0x270`），再强制锁定原生双脚微调（`param_3 = 1`），并用 RAII 守卫保护 `player + 0x1B8` 临时双脚修正，全程在栈上影子副本执行并仅写回非双脚属性槽位（`15..38` 与 `41..68`），绝不覆盖球员真实的左右脚与位置熟练度。
- **100% 存档安全、随时可卸**：不修改 `.fm` 存档结构；日后随时删除插件目录，存档照常载入、绝不坏档，多出来的属性会在下个月度更新日自然回落至原版平衡值。
- **与其他热门 FM27 插件完全共存**：
  - **[FM27 Engine Tuner](https://github.com/aa66609/fm27-engine-tuner)**：不写入越界属性、不扣减存档 CA，绝不触发 Engine Tuner 安全自动停用锁或导致球星分档降级。
  - **实时修改器（如 `fm27-studio`）**：为避免 Hook 冲突，仅拦截 RCA 计算函数与分配器外层函数，不碰内层分配器核心：
    - Steam `27.2.1`：`0x17B2850` + `0x17BC710`（避开 `0x17B6480`）
    - Steam `27.2.0`：`0x17B2410` + `0x17BC2D0`（避开 `0x17B6040`）
    - XGP `27.2.1`：`0x165B3E0` + `0x16660D0`（避开 `0x165EEC0`）
    - XGP `27.2.0`：`0x165A1A0` + `0x1664E90`（避开 `0x165DC80`）
  - **界面皮肤（如 `Jonukas Skin Enhanced`）**：零前置依赖、零快捷键冲突。
- **严格多版本校验机制**：仅在 `game_plugin.dll` 的 PE `(TimeDateStamp, SizeOfImage)` 匹配已验证平台配置，**且**两处逐版本 19 字节函数入口完全吻合时才安装 Hook；游戏大版本更新或遇到未适配版本时自动安全停用，防止闪退：

| 平台与游戏版本 | PE `TimeDateStamp` | PE `SizeOfImage` | 原生 Hook（RCA + 分配器） | 已验证构建配置 |
|---|---|---|---|---|
| **Steam (`27.2.1+2536568`)** | `0x6B1BD38E` | `0x188FF000` | `0x17B2850` + `0x17BC710` | 逐版本 19B 入口、5 处透传位点、14 组 `scope.rs` RVA |
| **Xbox PC Game Pass (`27.2.1+2536568`)** | `0x6B1BD113` | `0x178F4000` | `0x165B3E0` + `0x16660D0` | 逐版本 19B 入口、5 处已验证 XGP 透传位点、14 组已验证 XGP `scope.rs` RVA |
| **Steam (`27.2.0+2531741`)** | `0x6B132166` | `0x17FCC000` | `0x17B2410` + `0x17BC2D0` | 逐版本 19B 入口、5 处透传位点、14 组 `scope.rs` RVA |
| **Xbox PC Game Pass (`27.2.0+2531741`)** | `0x6B1323E5` | `0x17587000` | `0x165A1A0` + `0x1664E90` | 逐版本 19B 入口、5 处已验证 XGP 透传位点、14 组已验证 XGP `scope.rs` RVA |

---

## 仓库结构

```text
fm27-foot-ca-free/
├── Cargo.toml                         # Rust 双 crate 工作区
├── LICENSE                            # MIT 协议
├── README.md                          # 英文主说明
├── docs/
│   ├── README.zh-TW.md                # 繁体中文说明
│   ├── README.zh-CN.md                # 简体中文说明
│   ├── README.ko.md                   # 韩语说明
│   └── README.ja.md                   # 日语说明
├── crates/
│   ├── core/                          # fm27-foot-ca-core：配置解析、F2-CliffSafe 数学核心与 Steam/XGP 配置（src/profiles.rs）
│   └── native-hook/                   # fm27-foot-ca-hook (cdylib -> fm27_foot_ca_hook.dll)
├── plugin/                            # .NET 6 C# BepInEx 6 (IL2CPP) 加载器 (-> FM27FootCaFree.dll)
├── presets/                           # 内置 full / mild / observe 配置模板
├── assets/docs/                       # 文档横幅与封面素材
├── scripts/build-release.ps1          # 发布构建、三包打包与 SHA-256 生成脚本
└── .github/workflows/release.yml      # GitHub Actions CI 与自动发布工作流
```

## 从源码自行构建

需要 Windows x64 环境、Rust 1.88+（`x86_64-pc-windows-msvc`，Edition 2024）以及 `.NET 6+ SDK`（或 Visual Studio Roslyn `csc.exe` + FM27 BepInEx 6 引用库）：

```powershell
cargo test --workspace
powershell -ExecutionPolicy Bypass -File .\scripts\build-release.ps1
```

构建产物输出至 `dist/`：
- `dist/FM27FootCaFree-v1.2.1-full-1of20-win64.zip`
- `dist/FM27FootCaFree-v1.2.1-mild-10of20-win64.zip`
- `dist/FM27FootCaFree-v1.2.1-all-in-one-win64.zip`
- `dist/SHA256SUMS.txt`

## 协议与免责声明

采用 MIT 协议（[LICENSE](../LICENSE)），`Copyright (c) 2026 FM27 Foot-Free CA Contributors`。

> 本项目为独立非官方玩家开源项目，与 Sports Interactive Limited 及 SEGA 无任何关联，亦未获得其赞助、授权或背书。*Football Manager* 为 Sports Interactive Limited / SEGA 的注册商标。本仓库仅包含原创源代码，不包含任何游戏本体文件、游戏代码或专有数据。
