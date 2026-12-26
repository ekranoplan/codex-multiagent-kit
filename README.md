# codex-multiagent-kit

用途に合わせたテンプレートをプロジェクトにコピーし、Codex のマルチエージェント環境を準備します。

## 使い方

リポジトリのルートで `./init.sh <用途> <ワーキングディレクトリ>` を実行します。

```bash
./init.sh development ~/work/my-project
```

この例では、[開発用テンプレート](templates/development/) の `AGENTS.md`、`.codex/config.toml`、`.codex/agents/` を `~/work/my-project` にコピーします。

- コピー先のディレクトリがない場合は、作成するか確認します。
- 同名のファイルがある場合は、一覧を表示してまとめて上書きするか確認します。

どちらの確認も `y` または `Y` で続行します。Enter だけなら、ディレクトリの作成やファイルのコピーをせずに中止します。

## テンプレートの追加

`templates/` 直下に用途名のディレクトリを作り、コピーしたいファイルを配置します。ディレクトリ名をそのまま `init.sh` の第1引数に指定できます。

## ライセンス

[MIT License](LICENSE)
