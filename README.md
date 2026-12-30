# ccterminal

複数の Claude Code を1つの画面に並べ、返事を待っている作業を色と通知で知らせる、Windows 用のターミナル風アプリです。

> Anthropic の製品ではない、非公式のアプリです。Claude Code は含みません。利用には、Claude Code の導入とログインが別に必要です。

## できること

- **並列の管理**: 複数のセッションをタブで切り替え、最大4つまで並べて表示。実行中、入力待ち、完了、エラーをタブの色と記号で示し、入力待ちと完了などを Windows の通知で連絡
- **フォルダの確認**: 作業中のフォルダを画面の横に表示。ファイルの場所をセッションに入力することも可能
- **会話の再開**: 起動したときに、前回の配置と会話の続きを自動で表示。ほかのターミナルで使った会話も、履歴から再開可能

## 動作環境

| No | 項目 | 内容 |
|:---|:---|:---|
| 1 | OS | Windows 11（64ビット）で確認 |
| 2 | Claude Code | 2.1.358 で確認。状態の表示と通知には 2.1.295 以降が必要 |
| 3 | メモリ | 32GB の端末で確認。これより少ない場合は未確認 |

## 作り方

完成したインストーラーは配布していません。次の手順で作成します。

### 必要な道具

| No | 道具 | 確認した版 |
|:---|:---|:---|
| 1 | Node.js と npm | 24.22.1 と 11.19.1 |
| 2 | Rust（MSVC） | 1.100.0 |
| 3 | Visual Studio Build Tools（C++ によるデスクトップ開発） | 2022 |

### 手順

リポジトリの直下で、PowerShell から順に実行します。部品の取得のため、インターネットへの接続が必要です。

```powershell
npm.cmd ci
powershell -ExecutionPolicy Bypass -File scripts\fetch-conpty.ps1
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1
```

2行目は、擬似端末の部品（ConPTY）を公式の配布元から取得し、ハッシュ値を照合します。インストーラーは `src-tauri\target\release\bundle\nsis` にできます。署名は付きません。

## 試験

上の手順の1行目と2行目を済ませてから実行します。Claude Code の代役のプログラムを使うため、実物の Claude Code は起動しません。

```powershell
npm.cmd run rs
npm.cmd run ui
```

画面操作の試験では、道具の取得と、試験用のアプリの作成が先に必要です。ccterminal を終了してから実行します。

```powershell
powershell -ExecutionPolicy Bypass -File scripts\setup-e2e.ps1
npm.cmd run app:test
npm.cmd run fake
npm.cmd run e2e
```

`tests/e2e/real.e2e.ts` と、名前が `.pilot.mjs` で終わる試験は、上のコマンドでは動きません。実物の Claude Code を起動して使用量を消費する場合や、専用の準備が必要な場合があります。

## 保存する情報

| No | 項目 | 内容 |
|:---|:---|:---|
| 1 | 保存するもの | プロジェクトとセッションの名前、会話の番号、フォルダの場所、画面の配置、閉じたセッションの一覧。暗号化はなし |
| 2 | 保存しないもの | 会話の本文、Claude Code のログインの情報 |
| 3 | 読み取るもの | 履歴の一覧を表示するため、Claude Code が端末に残した会話の記録の一部 |
| 4 | 外部への送信 | ccterminal からはなし。Claude Code 自身の通信は、通常と同じ |

普段の Claude Code の設定ファイルは変更しません。

## 制限

- Codex など、Claude Code 以外の CLI には未対応
- 動作の確認は、端末1台によるもの
- npm で入れた Claude Code は、画面からの開始まで確認済み。会話は未確認
- 同じファイルを複数のセッションで同時に変更しても、注意の表示はなし

## ライセンス

このリポジトリのコードのライセンスは**未定**です。決まるまでは、利用、改変、再配布の許可はありません。

同梱する第三者の部品には、それぞれのライセンスが適用されます。一覧は [THIRD-PARTY-NOTICES.txt](src-tauri/THIRD-PARTY-NOTICES.txt) にあります。
