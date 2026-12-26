#!/usr/bin/env bash
set -euo pipefail

confirm_or_exit() {
    local answer
    printf '%s [y/N] ' "$1" >&2
    if ! IFS= read -r answer || [[ $answer != [yY] ]]; then
        printf 'コピーを中止しました。\n' >&2
        exit 1
    fi
}

if [[ $# -ne 2 || -z $1 || -z $2 ]]; then
    printf '使い方: %s <用途> <ワーキングディレクトリ>\n' "$0" >&2
    exit 2
fi

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd -P)
purpose=$1
template="$script_dir/templates/$purpose"
work_dir=$2

if [[ $purpose == */* || $purpose == . || $purpose == .. || ! -d $template || -L $template ]]; then
    printf '指定された用途のテンプレートがありません: %s\n' "$purpose" >&2
    exit 1
fi

if [[ ! -d $work_dir ]]; then
    if [[ -e $work_dir || -L $work_dir ]]; then
        printf 'コピー先がディレクトリではありません: %s\n' "$work_dir" >&2
        exit 1
    fi
    printf 'コピー先のディレクトリがありません: %s\n' "$work_dir" >&2
    confirm_or_exit '作成しますか？'
    mkdir -p -- "$work_dir"
fi

destination=$(CDPATH='' cd -- "$work_dir/" && pwd -P)
if [[ "$destination/" == "$template/"* ]]; then
    printf 'テンプレート自身やその配下にはコピーできません。\n' >&2
    exit 1
fi

# 通常ファイル同士の重複だけを上書きの確認対象にする。
conflicts=$(
    find "$template" -mindepth 1 -print0 | while IFS= read -r -d '' entry; do
        target="$destination/${entry#"$template"/}"
        if [[ ! -e $target && ! -L $target ]]; then
            continue
        elif [[ -L $entry || -L $target ]]; then
            printf 'シンボリックリンクと重複するため中止しました: %s\n' "$target" >&2
            exit 1
        elif [[ -f $entry && -f $target ]]; then
            printf '  %s\n' "$target"
        elif [[ ! -d $entry || ! -d $target ]]; then
            printf 'ファイルの種類が異なるため中止しました: %s\n' "$target" >&2
            exit 1
        fi
    done
)

copy_options=(-R --update=none)
if [[ -n $conflicts ]]; then
    printf '以下のファイルはすでに存在します。\n%s\n' "$conflicts" >&2
    confirm_or_exit '上書きしますか？'
    copy_options=(-R)
fi

cp "${copy_options[@]}" -- "$template/." "$destination/"
printf '%s のテンプレートを %s にコピーしました。\n' "$purpose" "$work_dir"
