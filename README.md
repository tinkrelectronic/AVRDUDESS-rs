# AVRDUDESS Unofficial Linux Port - A GUI for AVRDUDE

This is a GUI for AVRDUDE ([https://github.com/avrdudes/avrdude/](https://github.com/avrdudes/avrdude/)).


Forked from https://github.com/ZakKemble/AVRDUDESS

Ported by TinkRElectronic

Why? I like AVRDUDESS, I have used it for years. I really felt it deserved a linux port, I also wanted to port it to a more cross os compatability language.

Provided as is without warranty use at your own risk. 

![AVRDUDESS pic](screenshot.png "")

## Linux Port

Standalone Executable

## Linux Notes

When you get permissions issues with using the programmer you need to add it to the udev rules so your user can access it.

## TODO
Sort out Preset Manager better

Add drag & Drop Wayland (not really sure it's worth while)


## Updating AVRDUDE

The latest AVRDUDE can be downloaded from [https://github.com/avrdudes/avrdude/releases](https://github.com/avrdudes/avrdude/releases). In AVRDUDESS click on the options button and fill in the `avrdude` and `avrdude.conf` boxes with the locations of the new files by clicking on the `...` browse buttons.

## Building

Rustup (setup for targets)

cargo build --release (linux)

cargo build --release --target x86_64-pc-windows-gnu (windows)

In theory it should work on Windows and Mac too - if compiled to those tagets, however I'm Linux only.

