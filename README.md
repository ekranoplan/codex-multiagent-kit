# codex-multiagent-kit

用途に合わせたテンプレートをプロジェクトにコピーし、Codex のマルチエージェント環境を準備します。

## 使い方

リポジトリのルートで `./init.sh <用途> <ワーキングディレクトリ>` を実行します。

```bash
./init.sh development ~/work/my-project
```

この例では、[開発用テンプレート](templates/development/) の `AGENTS.md`、`.codex/config.toml`、`.codex/agents/` を `~/work/my-project` にコピーします。

- コピー先のディレクトリがなければ自動で作成します。
- 同名のファイルがある場合は、一覧を表示して上書きするか確認します。`y` または `Y` でまとめて上書きし、Enter だけなら何もコピーせずに中止します。

## テンプレートの追加

`templates/` 直下に用途名のディレクトリを作り、コピーしたいファイルを配置します。ディレクトリ名をそのまま `init.sh` の第1引数に指定できます。

## ライセンス

[MIT License](LICENSE)
