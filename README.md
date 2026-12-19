# relapse tui

lightweight terminal ui for relapse executor (props to joseph & epries for making it)

## build & run it

```sh
cd relapse-tui
cargo run --release
```

always use `--release` to start it up

## put it on your path

```sh
sudo cp target/release/relapse-tui /usr/local/bin/
relapse-tui
```

## don't want to compile

grab the prebuilt `relapse-tui-linux.zip` then:

```sh
chmod +x relapse-tui
./relapse-tui
```