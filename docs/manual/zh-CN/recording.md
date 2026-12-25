# 录制

## 音频

1. 在 **OPTIONS > Audio settings** 中选择设备。在 Windows 上，ASIO 的延迟最短。
2. 单击录制，选择 **Audio, into the arranger as an audio clip**，然后选择输入。
3. 停止即可完成。录音会放在轨道上演奏时的位置。

如需通过效果录制，请在混音轨道的右上角选择输入，用其底部的圆形按钮预备该轨道，然后从那里录制。

录音以 WAV 文件保存。首次保存工程之前，它们位于用户文件夹的 *Recorded* 文件夹中。保存窗口可将其移入工程文件夹。

如果程序或计算机在录制过程中停止，下次启动时会恢复已录制的内容并告知其位置。

## 音符

1. 连接键盘，并在 **OPTIONS > MIDI settings** 中将其打开。如果没有键盘，请使用 {key:Computer MIDI keyboard}：字母键即可演奏音符。
2. 在机架中选择乐器。
3. 单击录制，选择 **Notes and automation**，然后演奏。

音符会写入当前样式。节拍器（{key:Metronome}）和预备拍（{key:Count-in before recording}）可帮助您跟上节拍。使用 {key:Blend notes while recording} 时，新一遍录制会叠加到已有音符上。如果节奏不够准，请在钢琴卷帘中使用量化。

## 旋钮动作

在打开自动化的情况下录制，并移动 Lemon Studio 中的任意控件。在样式模式下，动作会写入样式。

## 听到自己的声音有延迟

延迟来自音频缓冲区。录制时请在 **OPTIONS > Audio settings** 中将其调小，如果声音出现爆音，再将其调大。
