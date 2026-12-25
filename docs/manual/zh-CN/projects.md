# 保存和打开工程

## 保存

{key:Save} 用于保存，{key:Save as...} 以其他名称保存，{key:Save new version} 保留旧文件并另存一个带编号的新文件。

首次保存时会询问名称和文件夹：

- **Create new project folder** 为歌曲创建单独的文件夹。请保持勾选。
- **Copy used samples to the project folder** 还会将采样的副本放入其中，使文件夹包含所需的一切。
- **Move** 会将首次保存之前的录音和渲染音频移入该文件夹。

工程是 `.lemon` 文件。

## 将歌曲转移到另一台计算机

**FILE > Export zipped project...** 会将工程及其采样和录音打包成一个文件，并列出未能找到的内容。其他厂商的插件不会打包：请在另一台计算机上同样安装。

## 打开 FL Studio 工程

**FILE > Open...** 也可打开 FL Studio 10 及更高版本的 `.flp` 文件。原文件绝不会被更改：保存时会生成新的 `.lemon` 文件。许多 FL Studio 自带的插件会被 Lemon Studio 的插件替代。其中一些无法读取 FL Studio 的设置，因此声音会有所不同。各插件的页面会对此加以说明。

## 备份

在您工作时，Lemon Studio 会备份已更改的工程。崩溃后，下次启动时会提供最近的备份。**FILE > Restore backup...** 可手动恢复。备份的频率和保留数量在 **OPTIONS > File settings** 中设置。

## 缺失的声音

如果采样被移动或删除，打开工程时会显示缺失文件列表。请选择要搜索的文件夹，或指定该文件。
