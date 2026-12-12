# FM27 Foot-Free CA（双足免占 CA，`v1.0.1`）

[English](../README.md) · [繁體中文](README.zh-TW.md) · **简体中文** · [한국어](README.ko.md) · [日本語](README.ja.md)

面向 **Football Manager 27（`27.2.0+2531741`）** 的轻量级开源 BepInEx 6 原生插件：让**左右脚能力不再占用球员的当前能力（CA）属性预算**，同时**绝不削弱单脚球星**、**不主动扣减也不直接改写存档 CA**，并内置**双版本**供玩家随时热重载切换。

![FM27 双足免占 CA — 左右脚不占当前能力](../assets/docs/banner-zh-cn.png)

---

## 为什么原版 FM27 的双足球员这么“亏属性”

在原版 FM27 的推荐能力（RCA）计算与月度属性分配逻辑中，逆足能力会吃掉一大块 CA 预算：

- 一名 **20/20 双足前锋**，光是逆足就要吃掉大约 **34～39 点 CA** 的属性空间——同等 CA 下，他的技术、精神、身体面板往往比单脚前锋矮上一截。
- 给小牛安排**逆足训练**（原版训练上限为 `1 → 9`）时，逆足每涨一点，其他属性就会在后续月度分配里被悄悄压低“还债”。
- 惯用脚不满 `20`（内部值 `< 100`）的球员，在原版 RCA 计算中还会撞上双倍加权断崖。

**FM27 Foot-Free CA** 通过经实测验证的 **`F2-CliffSafe`** 算法，拦截原生 RCA 计算（`0x17B2410`）与属性分配器（`0x17BC2D0`）：全程在栈上影子副本中免除逆足 CA 税，绝不改动球员真实的左右脚与位置熟练度，属性会在各自下一次月度更新日自动自然补涨。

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
    A["game_plugin.dll (FM 27.2.0)"] --> B["PE 版本指纹 + 19B 函数入口校验"]
    B --> C["RCA 计算 Hook (0x17B2410)"]
    B --> D["属性分配器 Hook (0x17BC2D0)"]

    C --> E{"调用方返回地址过滤"}
    E -- "最佳位置 / 位置训练推荐 / 重伤降 CA (5 处)" --> F["透传原版真实双脚 RCA"]
    E -- "日常成长 / 属性分配 / 评估与预览" --> G["栈上影子副本 + F2-CliffSafe"]

    D --> H["先用真实双脚预解析最佳位置 (+0x270)"]
    H --> I["锁定 param_3=1 并保护 +0x1B8 双脚临时修正"]
    I --> J["仅写回非双脚属性槽位 (15..38, 41..68)"]

    K["foot_ca_free.cfg (约 1 秒热重载)"] -.-> C
    K -.-> D
```

---

## 安装与使用

1. 确认 FM27 根目录已安装 **BepInEx 6 (Unity IL2CPP x64)**。
2. 前往 [Releases](https://github.com/aa66609/fm27-foot-ca-free/releases) 按需下载对应压缩包：
   - **双版本合集包**（内含两套预设）：`FM27FootCaFree-v1.0.1-all-in-one-win64.zip` — 打开 `1_Full_1of20`（彻底免脚）或 `2_Mild_10of20`（温和减税），将里面的 `BepInEx` 文件夹复制到 FM27 根目录。
   - **彻底免脚版单包（`1/20`）**：`FM27FootCaFree-v1.0.1-full-1of20-win64.zip` — 直接解压到 FM27 根目录。
   - **温和减税版单包（`10/20`）**：`FM27FootCaFree-v1.0.1-mild-10of20-win64.zip` — 直接解压到 FM27 根目录。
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

进入游戏并推进一天或查看球员属性页后，打开 `<FM27 游戏根目录>\BepInEx\plugins\FM27FootCaFree\FM27FootCaFree.log`。正常加载会看到类似如下日志：

```text
[2026-12-12T02:03:35Z] [INFO] FM27 Foot-Free CA v1.0.1 native hook starting...
[2026-12-12T02:03:35Z] [INFO] Loaded foot_ca_free.cfg: mode=full scope=global
[2026-12-12T02:04:18Z] [INFO] Installed FM27 27.2.0 Foot-Free CA v1.0.1 hooks on game_plugin.dll @ 0x7ff8c5650000: 0x17B2410 + 0x17BC2D0 (mode=full, scope=global)
[2026-12-12T02:05:14Z] [INFO] Active [0x17BC2D0]: alloc_hits=1 mode=full scope=global pos=0 ca=28 real_feet=(50,100) virt_feet=(5,100)
[2026-12-12T02:05:46Z] [INFO] Active [0x17B2410]: rca_hits=1 mode=full scope=global last_rca=77
```

| 日志现象 | 含义与处理方式 |
|---|---|
| 出现 `Installed ... hooks` 与 `Active [0x17BC2D0]` / `Active [0x17B2410]` | 插件 Hook 安装成功且已正常运行。 |
| 显示 `mode=off` 或 `mode=observe` | 打开 `foot_ca_free.cfg` 改为 `mode full` 或 `mode mild`，保存后约 1 秒自动热重载生效。 |
| `Startup aborted due to config error` | `foot_ca_free.cfg` 存在语法错误，从 `presets\` 复制一份模板覆盖后重启游戏即可。 |
| `unsupported game_plugin.dll build` 或入口字节校验不匹配 | 游戏版本更新导致函数偏移变化，插件已自动安全停用防闪退，等待适配更新即可。 |
| 完全没有生成 `FM27FootCaFree.log` | BepInEx 6 (IL2CPP x64) 未加载插件，请检查 `<FM27 游戏根目录>\BepInEx\LogOutput.log`。 |

---

## 安全性与 Mod 共存保证

- **零误伤单脚球星、最佳位置、转会身价与重伤机制**：采用 `F2-CliffSafe` 算法（保留原版单脚折扣，同时消除惯用脚 `< 20` 的双倍加权断崖），并通过 Win64 SEH 返回地址过滤，对年度最佳位置重算（返回 RVA `0x37C61D7`，对应调用点 `0x1837C61D2`）、位置训练推荐（返回 RVA `0x17711F2`，对应调用点 `0x1817711ED`）以及重伤永久降 CA 全部三处（返回 RVA `0x2F93AF5` / `0x2F93B4E` / `0x2F95435`，对应调用点 `0x182F93AF0` / `0x182F93B49` / `0x182F95430`）自动透传原版真实双脚，绝不误判最佳位置、污染转会身价或导致重伤多扣 CA。
- **零漂移锁脚**：属性分配器 Hook（`0x17BC2D0`）会先用真实双脚预解析最佳位置（`+0x270`），再强制锁定原生双脚微调（`param_3 = 1`），并用 RAII 守卫保护 `player + 0x1B8` 临时双脚修正，全程在栈上影子副本执行并仅写回非双脚属性槽位（`15..38` 与 `41..68`），绝不覆盖球员真实的左右脚与位置熟练度。
- **100% 存档安全、随时可卸**：不修改 `.fm` 存档结构；日后随时删除插件目录，存档照常载入、绝不坏档，多出来的属性会在下个月度更新日自然回落至原版平衡值。
- **与其他热门 FM27 插件完全共存**：
  - **[FM27 Engine Tuner](https://github.com/aa66609/fm27-engine-tuner)**：不写入越界属性、不扣减存档 CA，绝不触发 Engine Tuner 安全自动停用锁或导致球星分档降级。
  - **实时修改器（如 `fm27-studio`）**：仅 Hook `0x17B2410` 与 `0x17BC2D0`（主动避开 `0x17B6040`），与全部现有 Hook 零冲突。
  - **界面皮肤（如 `Jonukas Skin Enhanced`）**：零前置依赖、零快捷键冲突。
- **严格版本校验机制**：仅在 `game_plugin.dll` 的 PE `TimeDateStamp == 0x6B132166`、`SizeOfImage == 0x17FCC000` 且两处 19 字节函数入口完全吻合时才安装 Hook，游戏大版本更新时自动安全停用，防止闪退。

---

## 仓库结构

```text
fm27-foot-ca-free/
├── Cargo.toml                         # Rust 双 crate 工作区
├── LICENSE                            # MIT 协议与商标免责声明
├── README.md                          # 英文主说明
├── docs/
│   ├── README.zh-TW.md                # 繁體中文说明
│   ├── README.zh-CN.md                # 简体中文说明
│   ├── README.ko.md                   # 韩语说明
│   └── README.ja.md                   # 日语说明
├── crates/
│   ├── core/                          # fm27-foot-ca-core：配置解析与 F2-CliffSafe 数学核心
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
- `dist/FM27FootCaFree-v1.0.1-full-1of20-win64.zip`
- `dist/FM27FootCaFree-v1.0.1-mild-10of20-win64.zip`
- `dist/FM27FootCaFree-v1.0.1-all-in-one-win64.zip`
- `dist/SHA256SUMS.txt`

## 协议与免责声明

采用 MIT 协议（[LICENSE](../LICENSE)），`Copyright (c) 2026 FM27 Foot-Free CA Contributors`。

> 本项目为独立非官方玩家开源项目，与 Sports Interactive Limited 及 SEGA 无任何关联，亦未获得其赞助、授权或背书。*Football Manager* 为 Sports Interactive Limited / SEGA 的注册商标。本仓库仅包含原创源代码，不包含任何游戏本体文件、游戏代码或专有数据。
