# 西瓜大王 · v0.4.1 图稿

[舔嘴图标](../../../resources/icons/icon-1024.png)沿用 C 方案选定的表情。深可可色的粗线保留手绘的毛边，纸冠稍稍歪向一边。耳朵就是天线，吃掉的瓜越多，耳朵竖得越高。

![竖耳收信号的三格原画](states.png)

| 用途 | 素材 | 取图约定 |
| --- | --- | --- |
| 桌面与侧边栏 | [图标原稿](../../../resources/icons/icon-1024.png) | 在 `apps/desktop` 运行 `npm run icons` 生成各平台尺寸 |
| 连接按钮 | [三格图](../../../apps/desktop/src/assets/watermelon/states.webp) | 横向等分，每格 724 × 724，从左到右对应未连接、连接中、核心已启动 |
| 西瓜大王的工作日 | [四格图](../../../apps/desktop/src/assets/watermelon/workday.webp) | 上排为连接异常和网络检测，下排为重连和休息。上下两排的分界在原图第 476 像素 |

[主题样式](../../../apps/desktop/src/styles/watermelon.css)控制取图和明暗配色。四幅工作日插画在[设置页](../../screenshots/v0.4.1/workday.png)都能看到。

## 透明底（v0.5.2）

两张 WebP 已去掉纸底，尺寸和取图约定不变。做法是从画布边缘向内填充，碰到轮廓线就停，所以身体、爪子等与纸底同色的部分会保留。线条边缘按与纸底的色差换算透明度，避免留下浅色毛边。

首页和首次向导直接把插画放在卡片上，不加边框或裁切。设置、流量统计和校园网页的小图仍然用 `.puppy-paper` 垫纸底。替换素材时请同样使用透明底，并让四周留出空白。

## 本次修色记录

使用内置图像生成工具修改 C 方案的三格图。沿用原画的纸张颗粒，第三格的瓜瓤色以第一格为准。下方保留本次实际使用的提示词。

```text
Use case: precise-object-edit. Pixel-faithful single-color correction of this exact 3:1 horizontal three-dog drawing. Fix just ONE small area: the pale pink watermelon flesh in the bottom right third, between the paws of the RIGHTMOST happy dog whose two ears are up. Eyedropper-copy the exact vivid coral-red flesh of the FIRST slice at left and fill that pale peach flesh with the SAME vivid watermelon red #FA6662. All three pieces of watermelon must be an EXACT color match, equally deep, vibrant and saturated red. All THREE color patches of watermelon flesh must be identical. Preserve all three bites in the last slice, seeds, white pith and green rind unchanged. NO PALE PINK fruit. 第三只小狗手里瓜瓤的粉色全部更换为第一只和第二只手中同样饱和鲜红色，不随咬痕褪色。
Keep every other pixel as close to the original as possible. Do not change the background, colors elsewhere, linework, paper texture, spacing, facial expressions, green Wi-Fi, hand positions, crown, shape, size, ears or bite marks. Three original dog poses at identical positions. Preserve 3:1 ratio, exactly the same framing without cropping or adding anything. No text.
```
