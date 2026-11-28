# このforkでの変更点

[ultramonaka/open-tartarus-driver](https://github.com/ultramonaka/open-tartarus-driver) からのforkです。

## 追加機能: マウスクリック／連打

アナログキー（key01〜key20）に、マウスボタンを割り当てられるようにしました。

| 名前 | 動作 |
|---|---|
| `MOUSE_LEFT` / `MOUSE_RIGHT` | キーを押している間、ボタンを押しっぱなしにする |
| `MOUSE_LEFT_REPEAT` / `MOUSE_RIGHT_REPEAT` | キーを押している間、`[mouse] repeat_rate` 回/秒で連打する（既定20回/秒。1回ごとに周期の半分だけ押す。20回/秒なら25ms押して25ms離す） |

- 設定画面（`configui`）では、キー選択の分類で「マウス」を選びます。連打速度は「マウスクリック」パネルで設定します。
- 入力はキーと同じ `SendInput` で送ります。Interceptionなどのカーネルドライバは不要です。
- 連打が動くのはアナログキーに割り当てたときだけです。十字キー・ホイール・中クリックに割り当てた場合は、押しっぱなし版と同じ動作になります。
- キーを離したとき、レイヤーが切り替わったとき、設定を再読み込みしたとき、終了したときは、必ず連打を止めてボタンを離します。

```toml
[keys.default]
key01 = "MOUSE_LEFT_REPEAT"
key02 = "MOUSE_RIGHT_REPEAT"

[mouse]
repeat_rate = 20
```

## ローカルビルド

```powershell
.\build.ps1          # リリースビルド + テスト
.\build.ps1 -NoTest  # ビルドのみ
```

PATHに `cargo` がなければ、`G:\Tools\rust`（または環境変数 `TARTARUS_RUST_ROOT`）にあるrustupのRustを使います。
生成物は `tartarus_driver\target\release\tartarus_driver.exe` です。

## 注意

マルチプレイのサーバーでは、ソフトによる連打（オートクリッカー）を禁止していることが多いです。各サーバーのルールに従って使ってください。
