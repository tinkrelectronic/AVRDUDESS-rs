# AVRDUDESS Unofficial Linux Port - A GUI for AVRDUDE

This is a GUI for AVRDUDE ([https://github.com/avrdudes/avrdude/](https://github.com/avrdudes/avrdude/)).


Ported From https://github.com/ZakKemble/AVRDUDESS

Ported by TinkRElectronic

Why? I like AVRDUDESS, I have used it for years. I really felt it deserved a linux port, I also wanted to port it to a more cross os compatability language.
The main goal is to be as faithful as possible to AVRDUDESS original but also keep it light weight and compatable.

Though, I have one upgrade in the Bit Selector =)

Provided as is without warranty use at your own risk. 

![AVRDUDESS pic](screenshot.png "")
![AVRDUDESS pic2](screenshot2.png "")
## Linux Port

Standalone Executable

## Linux Notes

When you get permissions issues with using the programmer you need to add it to the udev rules so your user can access it.
Wayland Drag & Drop not working (Winit Bug) Launch in Xwayland if this is important to you.

## TODO

Translations

more UI refinments


## Updating AVRDUDE

The latest AVRDUDE can be downloaded from [https://github.com/avrdudes/avrdude/releases](https://github.com/avrdudes/avrdude/releases). In AVRDUDESS click on the options button and fill in the `avrdude` and `avrdude.conf` boxes with the locations of the new files by clicking on the `...` browse buttons.

## Building


cargo build --release (linux,windows,mac)

cargo build --release 

In theory it should work on Windows and Mac too - if compiled to those tagets, however I'm Linux only.

