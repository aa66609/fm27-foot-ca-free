# FM27 Foot-Free CA (`v1.1.0`)

[English](../README.md) · [繁體中文](README.zh-TW.md) · [简体中文](README.zh-CN.md) · [한국어](README.ko.md) · **日本語**

**Football Manager 27（`27.2.0+2531741` — Steam & Xbox PC Game Pass）** 向けの軽量・オープンソースな BepInEx 6 ネイティブプラグインです。**左右の足の能力値が選手の現在能力 (CA) 枠を圧迫する仕様を解除・軽減**しつつ、**片足型のスター選手を弱体化させず**、**セーブデータの CA を直接減らしたり書き換えたりもしません**。2つの標準モードを内蔵しており、設定ファイルを保存すればゲームを再起動せずに約1秒のホットリロードで切り替えられます。

![FM27 Foot-Free CA — 逆足による CA 消費をゼロに](../assets/docs/banner-hero.png)

---

## バニラ FM27 で両利き選手が能力面で損をする理由

バニラ FM27 の推奨現在能力 (RCA) の計算と毎月の能力値配分では、逆足の能力が CA 枠を大きく消費します。

- **左右とも 20/20 の両利きストライカー**は、逆足だけでおよそ **34〜39 CA** 分の能力枠を取られてしまい、同じ CA の片足型ストライカーに比べてテクニカル・メンタル・フィジカル全般が低く抑えられがちです。
- 若手選手に**逆足トレーニング**（バニラの上限は `1 → 9`）を行うと、逆足が伸びる代償として、毎月の能力調整で他の能力値が少しずつ削られてしまいます。
- 利き足が `20` 未満（内部値 `< 100`）の選手では、バニラの RCA 計算に含まれる二重加重ペナルティによって能力が大きく急落する現象も発生します。

**FM27 Foot-Free CA** は、検証済みの **`F2-CliffSafe`** アルゴリズムを用いてネイティブ RCA 計算（Steam `0x17B2410` / Xbox PC Game Pass `0x165A1A0`）と毎月の能力配分処理（`0x17BC2D0` / `0x1664E90`）をフックします。スタック上のシャドウコピーでのみ逆足コストを外して計算するため、実際の利き足・逆足やポジション適性は一切書き換えません。選手の能力値は、それぞれの次回月次更新日に自然な形で再配分・上昇していきます。

---

## モード選択（`foot_ca_free.cfg` 保存後、約1秒で自動ホットリロード）

| モード (`foot_ca_free.cfg`) | ペナルティ基準ライン | 20/20 両利き FW の解放 CA 目安 | バニラ `1→9` 逆足練習の CA 消費 | おすすめ対象 |
|---|---|---:|---|---|
| **`mode full`**（完全免除） | `1/20` | 約 **34〜39 CA** | **なし**（100% 免除・他能力の減少なし） | 両足による CA 消費を完全にゼロにし、若手の逆足練習でも他能力を減らしたくない場合 |
| **`mode mild`**（マイルド軽減） | `10/20` | 約 **16 CA** | あり *（バニラ練習上限は `9/20`）* | 生粋の両利き選手への過剰な CA ペナルティだけを軽減し（利き足 `< 20` の急落も解消）、全体のバランスを現実的に保ちたい場合 |
| **`mode custom N`** | `N/20`（`1..20`） | `N` に応じて変動 | `N < 9` のとき `N→9` 分は免除 | 独自の基準ラインを細かく指定したい上級者向け（`F2-CliffSafe` 保護あり） |
| **`mode observe`** | 観測のみ（変更なし） | `0` | — | 初回導入時の動作確認用（能力値への変更ゼロ、フック回数のみログ出力） |
| **`mode off`** | 無効 | `0` | — | アンインストールせずに一時的に 100% バニラ計算へ戻したい場合 |

### 適用範囲（`scope`）

- **`scope global`**（デフォルト）：自クラブ・AI クラブ・将来の生成選手を含め、ゲーム内すべての選手に公平に適用します（ネイティブの RCA 呼び出し全 29 箇所をカバー）。
- **`scope human_club`**：現在自分が指揮しているクラブの在籍選手のみに適用します（本契約・基礎/アマチュア契約・ローン移籍による加入・トライアル・ユーストライアル・B チーム契約の全 6 種別を認識し、ローン移籍で放出中の選手と代表チームは除外）。毎月の成長・ポジション練習・能力配分は通常通り機能しますが、ゲーム内 UI やゲーム内エディタ (IGE) の RCA プレビュー（`get_property`）はクラブ契約ポインタを持たないスタックコピーを渡す仕様により、安全を優先してバニラ RCA の表示にフォールバックします（UI プレビューの表示まで揃えたい場合は `scope global` をおすすめします）。

---

## 内部処理フロー

```mermaid
flowchart LR
    A["game_plugin.dll (FM 27.2.0 Steam / XGP)"] --> B["マルチビルド PE (TS, SOI) + ビルド別 19B プロローグ照合"]
    B --> C["RCA 計算フック (0x17B2410 / 0x165A1A0)"]
    B --> D["能力配分フック (0x17BC2D0 / 0x1664E90)"]

    C --> E{"呼び出し元リターンアドレス判定"}
    E -->|"最適ポジション / ポジション練習推奨 / 重傷 CA 低下 (5箇所)"| F["本来の両足によるバニラ RCA をそのまま返す"]
    E -->|"成長 / 能力配分 / UI プレビュー"| G["スタック上のシャドウコピー + F2-CliffSafe"]

    D --> H["先に本来の両足で最適ポジションを確定"]
    H --> I["param_3=1 固定 & +0x1B8 足の一時補正を保護"]
    I --> J["足以外の能力スロットのみ書き戻し (15..38, 41..68)"]

    K["foot_ca_free.cfg (約1秒ホットリロード)"] -.-> C
    K -.-> D
```

---

## インストール方法

1. FM27 のルートフォルダ（`fm.exe` があるフォルダ）に **BepInEx 6 (Unity IL2CPP x64)** が導入済みであることを確認します。
   - **Steam**：`<SteamLibrary>\steamapps\common\Football Manager 27\`
   - **Xbox PC Game Pass（XGP / Microsoft Store）**：通常は `<ドライブ>:\XboxGames\Football Manager 27\Content\`（`fm.exe` の配置先。ロックされた旧来の `WindowsApps` インストール環境は Mod 導入不可です）
2. [Releases](https://github.com/aa66609/fm27-foot-ca-free/releases) から希望するパッケージをダウンロードします。
   - **オールインワン版**（両プリセット同梱）：`FM27FootCaFree-v1.1.0-all-in-one-win64.zip` — `1_Full_1of20` または `2_Mild_10of20` 内の `BepInEx` フォルダを FM27 のルートフォルダへコピーします。
   - **完全免除版（`1/20`）単体**：`FM27FootCaFree-v1.1.0-full-1of20-win64.zip` — FM27 のルートフォルダへそのまま展開します。
   - **マイルド軽減版（`10/20`）単体**：`FM27FootCaFree-v1.1.0-mild-10of20-win64.zip` — FM27 のルートフォルダへそのまま展開します。
   *（どちらの版も DLL 本体と `presets\` 内のテンプレートは完全に同一で、初期設定の `foot_ca_free.cfg` のみが異なります。）*
3. 展開後のフォルダ構成が以下のようになっていることを確認します。
   ```text
   <FM27 インストールフォルダ>\BepInEx\plugins\FM27FootCaFree\
   ├── FM27FootCaFree.dll        # BepInEx 6 (.NET 6 IL2CPP) ローダー
   ├── fm27_foot_ca_hook.dll     # x64 ネイティブ Rust フック
   ├── foot_ca_free.cfg          # 設定ファイル（保存後約1秒でホットリロード）
   └── presets\                  # full / mild / observe テンプレート
   ```
4. ゲームを起動してセーブデータをロードします。既存の両利き選手は、セーブデータを手動で編集しなくても、それぞれの次回月次更新日（ゲーム内 1〜28 日以内）に自動で能力が再配分・上昇します。
   *（補足：`CA <= 99` の若手や下部リーグの両利き選手に限り、能力が追いつく前の初回再配分月だけバニラの `max_RCA + 1` 上限によりプラス成長が一時的に 1 ポイント抑えられることがありますが、翌月以降は通常通り成長します。`CA >= 100` の選手には影響ありません。）*

---

## `FM27FootCaFree.log` で動作を確認する

ゲームを起動して 1 日進めるか選手のプロフィール画面を開いたあと、`<FM27 インストールフォルダ>\BepInEx\plugins\FM27FootCaFree\FM27FootCaFree.log` を開きます。正常に動作していれば、次のようなログが記録されています。

```text
[2026-12-12T02:03:35Z] [INFO] FM27 Foot-Free CA v1.1.0 native hook starting...
[2026-12-12T02:03:35Z] [INFO] Loaded foot_ca_free.cfg: mode=full scope=global
[2026-12-12T02:04:18Z] [INFO] Installed FM27 27.2.0 (Steam) Foot-Free CA v1.1.0 hooks on game_plugin.dll @ 0x7ff8c5650000: 0x17b2410 + 0x17bc2d0 (mode=full, scope=global)
[2026-12-12T02:05:14Z] [INFO] Active [0x17bc2d0]: alloc_hits=1 mode=full scope=global pos=0 ca=28 real_feet=(50,100) virt_feet=(5,100)
[2026-12-12T02:05:46Z] [INFO] Active [0x17b2410]: rca_hits=1 mode=full scope=global last_rca=77
```

> **Xbox PC Game Pass 補足**：XGP 環境では `FM27 27.2.0 (Xbox Game Pass)` と `0x165a1a0 + 0x1664e90`（および `Active [0x1664e90]` / `Active [0x165a1a0]`）が出力されます。XGP の初回起動時（Xbox Live / Gaming Services のサインインやコールド起動など）は `game_plugin.dll` の読み込みに時間がかかることがありますが、初期化スレッドはタイムアウトまで最大 **600 秒** 待機します（60 秒経過時点で情報ログを 1 回出力）。
>
> **ゲーム内エディタ（IGE）と外部エディタ（FMRTE）の表示差**：フックされたネイティブ RCA を参照するのはゲーム標準の IGE（`scope global`）のみで、能力再配分前は「推奨 CA < CA」、再配分後は「推奨 CA ≈ CA」と表示されます。一方 **FMRTE** などの外部エディタは独自のバニラ計算式で推奨 CA を算出するため、両利き選手の能力値が実際に上昇した後（CA と実際の両足能力は不変）は FMRTE 上で **推奨 CA が CA より大きく上回る**（例：`+20〜35 CA`）表示になります。これは解放された能力ポイントが正常に反映されている証拠です。

| ログの内容 | 原因と対処 |
|---|---|
| `Installed ... hooks` および `Active [0x17bc2d0]` / `Active [0x17b2410]` *（XGP：`0x1664e90` / `0x165a1a0`）* | プラグインとフックが正常に動作しています。 |
| `mode=off` または `mode=observe` | `foot_ca_free.cfg` を `mode full` または `mode mild` に変更して保存すれば、約 1 秒で反映されます。 |
| `Startup aborted due to config error` | `foot_ca_free.cfg` に構文エラーがあります。`presets\` からテンプレートをコピーし直して FM27 を再起動してください。 |
| PE 識別・プロローグ不一致エラー | FM27 のアップデートでネイティブ関数の位置が変わっており、クラッシュ防止のためフックを自動停止しています。Releases ページで対応版を確認してください。 |
| `FM27FootCaFree.log` が作られない | BepInEx 6 (IL2CPP x64) がプラグインを読み込めていません。`<FM27 インストールフォルダ>\BepInEx\LogOutput.log` を確認してください。 |

---

## 安全性と他 Mod との共存

- **片足スター選手・最適ポジション・市場価値・重傷処理への悪影響ゼロ**：検証済みの `F2-CliffSafe` アルゴリズムにより、バニラの片足選手に対する CA 軽減仕様を保ちつつ利き足 `< 20` の二重加重による急落を解消します。さらに Win64 SEH 対応の呼び出し元リターンアドレス判定により、各ビルドで検証済みの 5 箇所のリターン RVA——年次の最適ポジション再計算（Steam `0x37C61D7` / XGP `0x343E872`）、ポジション練習の推奨判定（Steam `0x17711F2` / XGP `0x161F26A`）、および重傷による恒久的な CA 低下判定のペア全 3 箇所（Steam `0x2F93AF5` / `0x2F93B4E` / `0x2F95435`、XGP `0x2CB7728` / `0x2CB778D` / `0x2CBA139`）——には本来の両足によるバニラ RCA をそのまま渡すため、最適ポジションの逆転・市場価値の歪み・重傷ペナルティの悪化は一切起きません。
- **両足能力値の意図しない変動ゼロ**：配分フック（Steam `0x17BC2D0` / Xbox PC Game Pass `0x1664E90`）は本来の両足で最適ポジション（`+0x270`）を先に確定したうえで、ネイティブの足能力調整を無効化（`param_3 = 1`、`step/20 == 0`）し、`player + 0x1B8` の一時的な足補正を保護しながらスタック上のシャドウコピーで計算して足以外の能力スロット（`15..38`・`41..68`）だけを書き戻します。実際の左右の足やポジション適性には一切触れません。
- **セーブデータ 100% 安全・いつでもアンインストール可能**：`.fm` セーブデータの構造には一切手を加えないため、フォルダを削除してもそのまま読み込めます。増加分の能力値も翌月の更新で自然にバニラ水準へ戻ります。
- **他の主要 FM27 Mod と完全共存**：
  - **[FM27 Engine Tuner](https://github.com/aa66609/fm27-engine-tuner)**：範囲外の能力値を書き込んだりセーブデータの CA を下げたりしないため、Engine Tuner の安全停止ガードやスター選手層の判定に干渉しません。
  - **ライブエディタ（`fm27-studio` 等）**：内部の配分コア（`0x17B6040` / `0x165DC80`）を避けて Steam `0x17B2410` + `0x17BC2D0` / XGP `0x165A1A0` + `0x1664E90` のみをフックするため、フックが競合しません。
  - **UI スキン（`Jonukas Skin Enhanced` 等）**：依存関係もホットキーの競合もありません。
- **厳格なマルチビルド・バージョン検証**：`game_plugin.dll` の PE `(TimeDateStamp, SizeOfImage)` が検証済みの対応プラットフォームプロファイルと一致し、**かつ**ビルド別の 19 バイト関数プロローグ 2 箇所が完全一致したときにのみフックをインストールします。将来のアップデートや未対応ビルドではクラッシュを防ぐため自動で無効化されます。

| 対応プラットフォーム（`27.2.0+2531741`） | PE `TimeDateStamp` | PE `SizeOfImage` | ネイティブフック（RCA + 配分） | 検証済みビルドプロファイル |
|---|---|---|---|---|
| **Steam** | `0x6B132166` | `0x17FCC000` | `0x17B2410` + `0x17BC2D0` | ビルド別 19B プロローグ、パススルー 5 箇所、`scope.rs` RVA 14 件 |
| **Xbox PC Game Pass（XGP / Microsoft Store）** | `0x6B1323E5` | `0x17587000` | `0x165A1A0` + `0x1664E90` | ビルド別 19B プロローグ、検証済み XGP パススルー 5 箇所、検証済み XGP `scope.rs` RVA 14 件 |

---

## リポジトリ構成

```text
fm27-foot-ca-free/
├── Cargo.toml                         # 2クレート構成の Cargo ワークスペース
├── LICENSE                            # MIT ライセンス
├── README.md                          # 英語ドキュメント（標準）
├── docs/
│   ├── README.zh-TW.md                # 繁体字中国語ドキュメント
│   ├── README.zh-CN.md                # 簡体字中国語ドキュメント
│   ├── README.ko.md                   # 韓国語ドキュメント
│   └── README.ja.md                   # 日本語ドキュメント
├── crates/
│   ├── core/                          # fm27-foot-ca-core：設定パーサ＆F2-CliffSafe 計算コア
│   └── native-hook/                   # fm27-foot-ca-hook (cdylib -> fm27_foot_ca_hook.dll；Steam/XGP profiles.rs)
├── plugin/                            # .NET 6 C# BepInEx 6 (IL2CPP) ローダー (-> FM27FootCaFree.dll)
├── presets/                           # 同梱 full / mild / observe テンプレート
├── assets/docs/                       # ドキュメント用バナー＆FMScout カバー画像
├── scripts/build-release.ps1          # リリースビルド・3種 ZIP 梱包＆SHA-256 生成スクリプト
└── .github/workflows/release.yml      # GitHub Actions CI＆自動リリースワークフロー
```

## ソースからビルドする

Windows x64 環境で、Rust 1.88+（`x86_64-pc-windows-msvc`、Edition 2024）と `.NET 6+ SDK`（または Visual Studio の Roslyn `csc.exe` + FM27 BepInEx 6 参照アセンブリ）を用意してください。

```powershell
cargo test --workspace
powershell -ExecutionPolicy Bypass -File .\scripts\build-release.ps1
```

ビルド成果物は `dist/` に出力されます。
- `dist/FM27FootCaFree-v1.1.0-full-1of20-win64.zip`
- `dist/FM27FootCaFree-v1.1.0-mild-10of20-win64.zip`
- `dist/FM27FootCaFree-v1.1.0-all-in-one-win64.zip`
- `dist/SHA256SUMS.txt`

## ライセンスと免責事項

**[MIT License](../LICENSE)** で公開しています（`Copyright (c) 2026 FM27 Foot-Free CA Contributors`）。

> **非公式ファンツール**：本プロジェクトは有志による独立した非公式オープンソースプロジェクトであり、**Sports Interactive Limited** および **SEGA** とは一切関係ありません。*Football Manager* は Sports Interactive Limited / SEGA の商標または登録商標です。本リポジトリには自作のソースコードのみを収録しており、ゲーム本体の実行ファイル・コード・固有データは一切含んでいません。
