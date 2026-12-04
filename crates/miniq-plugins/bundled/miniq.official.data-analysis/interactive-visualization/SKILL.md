---
name: interactive-visualization
displayName: 交互图表
description: 画图解释数学、导数、物理、算法和数据变化，在聊天内展示可拖动滑块、播放动画或调整参数的交互图表。Build an interactive chart or educational visualization inline in chat.
version: 1
origin: bundled
---

# 交互图表

用滑块和动画演示参数怎样改变曲线、点和数值。生成图表的数据，miniQ 负责显示坐标轴、图例、展开、播放、暂停和重置。短说明放在图表之前。在当前会话用 `tool_search` 查找 `select:create_chart_artifact`。

工具参数包括 `title` 和 `spec`。例如用抛物线上的两点解释割线斜率：

```json
{
  "title": "割线如何逼近切线",
  "spec": {
    "parameter": {"label": "步长 h", "values": [0.01, 0.6, 1.2]},
    "x": [0, 3], "y": [0, 7],
    "series": [
      {"label": "y = x²", "points": [[0,0],[0.5,0.25],[1,1],[1.5,2.25],[2,4],[2.5,6.25]]},
      {"label": "割线", "dashed": true, "markers": true,
       "frames": [[[1,1],[1.01,1.0201]],[[1,1],[1.6,2.56]],[[1,1],[2.2,4.84]]]},
      {"label": "切线", "points": [[0.5,0],[3,5]]}
    ],
    "readouts": [{"label": "割线斜率", "values": [2.01, 2.6, 3.2]}]
  }
}
```

这是简短的格式示意。正式演示建议给曲线提供更密集的采样点，滑块建议用至少 30 个样本。参数数组按升序排列，长度为 2 到 241。静态序列用 `points`，动态序列用 `frames`，后一种为每个参数值提供一组点。每组 1 到 384 个点，最多 6 个序列和 6 个读数。所有读数按同一组参数值排列。坐标范围固定并覆盖动画，单点会画成圆点，`markers` 可在折线上加圆点。输入仅使用数字、标签和样式开关。

工具返回 `artifactId` 后，在助手正文对应的位置写一个闭合围栏。块内只写返回的 ID：

```miniq-chart
art_0123456789abcdef0123456789abcdef
```

工具尚未成功时，依据错误修正输入，或给出清晰的静态说明。避免在回复里重复整份数据。
