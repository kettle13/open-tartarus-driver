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

## 追加機能: 入力の確認（`probe`）

未対応のボタン（インジケーター横の丸いボタンなど）を押したとき、PCに何が届くかを調べるための読み取り専用モードです。**入力は一切送りません。**

```powershell
bin\probe.bat          # 60秒間記録（bin\probe.bat 120 で秒数を変更）
```

- 実行前に、ドライバ（`start.bat` やトレイ常駐）とSynapseを終了しておきます。
- 記録対象は2つあります。結果は画面と `logs\run.log` に出ます。
  - **HIDデータ**（`HID ...` 行）: Tartarusから届くデータです。20キーは「keyNN pressed / released」と表示されるので、キー番号の確認にも使えます。
  - **キーボード／マウス入力**（`RAW ...` 行）: Windowsが扱うキーボード・マウス入力のうち、**Tartarusから来たものだけ**を記録します。他のキーボードの打鍵は記録しません。
- ボタンを押しても何も出なければ、そのボタンは本体の中で処理されていて、PCには届いていないと判断できます。

## ローカルビルド

```powershell
.\build.ps1          # リリースビルド + テスト
.\build.ps1 -NoTest  # ビルドのみ
```

PATHに `cargo` がなければ、`G:\Tools\rust`（または環境変数 `TARTARUS_RUST_ROOT`）にあるrustupのRustを使います。

ビルドが終わると、`bin\` に実行に必要なものがそろいます（`bin\` はgitの管理外です）。

| ファイル | 内容 |
|---|---|
| `tartarus_driver.exe` | 本体（ビルドのたびに更新） |
| `start.bat` | コンソール表示で起動。終了後にログの場所を表示して止まる |
| `start-tray.bat` | タスクトレイ常駐で起動 |
| `configui.bat` | 設定画面をブラウザで開く |
| `config.toml` | 設定。**ないときだけ**作る（再ビルドしても上書きしない）。初期状態は key01=左連打、key02=右連打 |
| `logs\run.log` | 実行ログ（自動作成） |

`bin` フォルダは丸ごと別の場所へ移しても動きます。

## 注意

マルチプレイのサーバーでは、ソフトによる連打（オートクリッカー）を禁止していることが多いです。各サーバーのルールに従って使ってください。
