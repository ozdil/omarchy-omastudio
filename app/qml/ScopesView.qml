import QtQuick
import QtQuick.Layouts
import QtQuick.Controls

Rectangle {
    id: root
    implicitWidth: 260
    implicitHeight: 165
    radius: Theme.radiusMd
    color: Theme.bgDark
    border.color: Theme.border
    border.width: 1

    property var histData: null
    property bool showClippingHighlights: false
    property bool showClippingShadows: false
    property int activeScope: 0 // 0: Histogram, 1: Waveform, 2: Parade, 3: Vectorscope

    signal toggleHighlightMask()
    signal toggleShadowMask()

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 8
        spacing: 6

        // Top Control Bar: Mode Tabs + Clipping Toggles (the toggles wrap to a second
        // line, together, when the column is narrow)
        Flow {
            Layout.fillWidth: true
            spacing: 4

            // Scope mode tabs
            RowLayout {
                spacing: 2
                property var modes: [
                    { name: qsTr("HIST"), idx: 0 },
                    { name: qsTr("WAVE"), idx: 1 },
                    { name: qsTr("PARADE"), idx: 2 },
                    { name: qsTr("VECTOR"), idx: 3 }
                ]

                Repeater {
                    model: parent.modes
                    delegate: Rectangle {
                        required property var modelData
                        implicitWidth: modeText.implicitWidth + 8
                        implicitHeight: Theme.px(11) + 8
                        radius: Theme.r(3)
                        property bool isCur: root.activeScope === modelData.idx
                        color: isCur ? Theme.controlFill("selected") : Theme.bgCard
                        border.color: isCur ? "transparent" : Theme.controlBorder("normal")
                        border.width: 1

                        Text {
                            id: modeText
                            anchors.centerIn: parent
                            text: modelData.name
                            textFormat: Text.PlainText
                            font.pixelSize: Theme.px(11)
                            font.weight: Font.Bold
                            font.family: Theme.monoFont
                            color: parent.isCur ? Theme.accent : Theme.textDim
                        }

                        MouseArea {
                            anchors.fill: parent
                            cursorShape: Qt.PointingHandCursor
                            onClicked: {
                                root.activeScope = modelData.idx;
                                scopeCanvas.requestPaint();
                            }
                        }
                        KeyFocus {
                            name: modelData.name
                            role: Accessible.PageTab
                            checkable: true
                            checked: root.activeScope === modelData.idx
                            onActivated: {
                                root.activeScope = modelData.idx;
                                scopeCanvas.requestPaint();
                            }
                        }
                    }
                }
            }

            // The two clipping readouts stay together, so a narrow column moves both
            // to the next line instead of splitting them
            RowLayout {
                spacing: 4

                // Shadow clipping button
                Rectangle {
                    implicitWidth: shadowText.implicitWidth + 8
                    implicitHeight: Theme.px(11) + 8
                    radius: Theme.r(3)
                    color: root.showClippingShadows ? Theme.shadowClip : Theme.withAlpha(Theme.shadowClip, 0.15)
                    border.color: Theme.shadowClip

                    Text {
                        id: shadowText
                        anchors.centerIn: parent
                        text: qsTr("[S] %1%", "S: shadow clipping").arg(root.histData ? root.histData.shadow_clipping_percent.toFixed(1) : "0.0")
                        textFormat: Text.PlainText
                        font.pixelSize: Theme.px(11)
                        font.family: Theme.monoFont
                        color: root.showClippingShadows ? Theme.onColor(Theme.shadowClip) : Theme.shadowClip
                    }

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        hoverEnabled: true
                        ToolTip.visible: containsMouse
                        ToolTip.delay: 500
                        ToolTip.text: qsTr("Clipped shadows. Click to show them on the photo.")
                        onClicked: {
                            root.toggleShadowMask();
                        }
                    }
                    KeyFocus {
                        name: shadowText.text
                        checkable: true
                        checked: root.showClippingShadows
                        onActivated: root.toggleShadowMask()
                    }
                }

                // Highlight clipping button
                Rectangle {
                    implicitWidth: highText.implicitWidth + 8
                    implicitHeight: Theme.px(11) + 8
                    radius: Theme.r(3)
                    color: root.showClippingHighlights ? Theme.highlightClip : Theme.withAlpha(Theme.highlightClip, 0.15)
                    border.color: Theme.highlightClip

                    Text {
                        id: highText
                        anchors.centerIn: parent
                        text: qsTr("[H] %1%", "H: highlight clipping").arg(root.histData ? root.histData.highlight_clipping_percent.toFixed(1) : "0.0")
                        textFormat: Text.PlainText
                        font.pixelSize: Theme.px(11)
                        font.family: Theme.monoFont
                        color: root.showClippingHighlights ? Theme.onColor(Theme.highlightClip) : Theme.highlightClip
                    }

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        hoverEnabled: true
                        ToolTip.visible: containsMouse
                        ToolTip.delay: 500
                        ToolTip.text: qsTr("Clipped highlights. Click to show them on the photo.")
                        onClicked: {
                            root.toggleHighlightMask();
                        }
                    }
                    KeyFocus {
                        name: highText.text
                        checkable: true
                        checked: root.showClippingHighlights
                        onActivated: root.toggleHighlightMask()
                    }
                }
            }
        }

        // Scope Display Canvas
        Rectangle {
            Layout.fillWidth: true
            Layout.fillHeight: true
            radius: Theme.radiusSm
            color: Theme.bgDark
            border.color: Theme.border
            border.width: 1
            clip: true

            Canvas {
                id: scopeCanvas
                // Labels are drawn, so a language switch repaints
                property string language: Qt.uiLanguage
                onLanguageChanged: requestPaint()
                anchors.fill: parent
                anchors.margins: 4
                antialiasing: true

                onPaint: {
                    var ctx = getContext("2d");
                    ctx.clearRect(0, 0, width, height);

                    if (!root.histData) {
                        ctx.fillStyle = String(Theme.textDim);
                        ctx.font = "" + Theme.px(9) + "px '" + Theme.monoFont + "'";
                        ctx.textAlign = "center";
                        ctx.textBaseline = "middle";
                        ctx.fillText(qsTr("No photo"), width / 2, height / 2);
                        return;
                    }

                    if (root.activeScope === 0) {
                        drawHistogram(ctx, width, height);
                    } else if (root.activeScope === 1) {
                        drawWaveform(ctx, width, height);
                    } else if (root.activeScope === 2) {
                        drawParade(ctx, width, height);
                    } else if (root.activeScope === 3) {
                        drawVectorscope(ctx, width, height);
                    }
                }

                // 1. Classic RGB + Luma Histogram
                function drawHistogram(ctx, w, h) {
                    var maxVal = root.histData.max_count || 1;
                    var red = root.histData.red || [];
                    var green = root.histData.green || [];
                    var blue = root.histData.blue || [];
                    var luma = root.histData.luma || [];
                    var dark = Theme.isDarkTheme;

                    // Grid lines (25%, 50%, 75%)
                    ctx.strokeStyle = String(Theme.border);
                    ctx.lineWidth = 1;
                    for (var g = 1; g < 4; g++) {
                        var gx = (w * g) / 4;
                        ctx.beginPath();
                        ctx.moveTo(gx, 0);
                        ctx.lineTo(gx, h);
                        ctx.stroke();
                    }

                    function drawCurve(data, strokeCol, fillCol) {
                        if (!data || data.length === 0) return;
                        ctx.beginPath();
                        ctx.moveTo(0, h);
                        for (var i = 0; i < 256; i++) {
                            var x = (i / 255.0) * w;
                            var v = data[i] || 0;
                            var y = h - (v / maxVal) * (h - 6);
                            ctx.lineTo(x, y);
                        }
                        ctx.lineTo(w, h);
                        ctx.closePath();
                        if (fillCol) {
                            ctx.fillStyle = fillCol;
                            ctx.fill();
                        }
                        ctx.strokeStyle = strokeCol;
                        ctx.lineWidth = 1.2;
                        ctx.stroke();
                    }

                    ctx.globalCompositeOperation = dark ? "screen" : "source-over";
                    drawCurve(red, dark ? "#f7768e" : "#d20f39", dark ? "rgba(247, 118, 142, 0.12)" : "rgba(210, 15, 57, 0.14)");
                    drawCurve(green, dark ? "#9ece6a" : "#40a02b", dark ? "rgba(158, 206, 106, 0.12)" : "rgba(64, 160, 43, 0.14)");
                    drawCurve(blue, dark ? "#7aa2f7" : "#1e66f5", dark ? "rgba(122, 162, 247, 0.12)" : "rgba(30, 102, 245, 0.14)");
                    drawCurve(luma, Theme.withAlpha(Theme.textMain, dark ? 0.45 : 0.6), null);
                    ctx.globalCompositeOperation = "source-over";
                }

                // 2. DaVinci Luma Waveform (0 - 100 IRE)
                function drawWaveform(ctx, w, h) {
                    var wf = root.histData.waveform_luma || [];
                    if (wf.length < 64 * 32) return;

                    // Draw IRE grid lines (0, 20, 40, 60, 80, 100 IRE)
                    ctx.strokeStyle = String(Theme.border);
                    ctx.lineWidth = 1;
                    ctx.fillStyle = String(Theme.textDim);
                    ctx.font = "" + Theme.px(7) + "px '" + Theme.monoFont + "'";
                    ctx.textAlign = "left";

                    var ireLabels = [100, 80, 60, 40, 20, 0];
                    for (var k = 0; k < ireLabels.length; k++) {
                        var gy = (k / 5.0) * (h - 10) + 5;
                        ctx.beginPath();
                        ctx.moveTo(0, gy);
                        ctx.lineTo(w, gy);
                        ctx.stroke();
                        ctx.fillText(ireLabels[k] + "%", 2, gy - 2);
                    }

                    // Plot waveform column bins batched by 8 quantized alpha buckets (zero per-cell string allocations)
                    var colW = w / 64.0;
                    var rowH = (h - 10) / 32.0;
                    var buckets = [[], [], [], [], [], [], [], []];

                    for (var r = 0; r < 32; r++) {
                        var py = h - 5 - (r + 1) * rowH;
                        for (var c = 0; c < 64; c++) {
                            var intensity = wf[r * 64 + c];
                            if (intensity > 2) {
                                var b = Math.min(7, (intensity * 8) >> 8);
                                buckets[b].push(c * colW, py);
                            }
                        }
                    }
                    ctx.fillStyle = Theme.isDarkTheme ? "#7dcfff" : "#04a5e5";
                    for (var bi = 0; bi < 8; bi++) {
                        var pts = buckets[bi];
                        if (pts.length === 0) continue;
                        ctx.globalAlpha = ((bi + 0.5) / 8.0) * 0.85;
                        ctx.beginPath();
                        for (var pi = 0; pi < pts.length; pi += 2) {
                            ctx.rect(pts[pi], pts[pi + 1], colW, rowH + 0.5);
                        }
                        ctx.fill();
                    }
                    ctx.globalAlpha = 1.0;
                }

                // 3. DaVinci RGB Parade (Red, Green, Blue side-by-side)
                function drawParade(ctx, w, h) {
                    var pr = root.histData.parade_r || [];
                    var pg = root.histData.parade_g || [];
                    var pb = root.histData.parade_b || [];
                    if (pr.length < 32 * 32) return;
                    var dark = Theme.isDarkTheme;
                    var redHex = dark ? "#f7768e" : "#d20f39";
                    var greenHex = dark ? "#9ece6a" : "#40a02b";
                    var blueHex = dark ? "#7aa2f7" : "#1e66f5";

                    var channelW = w / 3.0;
                    var colW = channelW / 32.0;
                    var rowH = (h - 10) / 32.0;

                    // Channel dividers and labels
                    ctx.strokeStyle = String(Theme.border);
                    ctx.lineWidth = 1;
                    ctx.beginPath();
                    ctx.moveTo(channelW, 0); ctx.lineTo(channelW, h);
                    ctx.moveTo(channelW * 2, 0); ctx.lineTo(channelW * 2, h);
                    ctx.stroke();

                    ctx.font = "" + Theme.px(8) + "px '" + Theme.monoFont + "'";
                    ctx.textAlign = "center";
                    ctx.fillStyle = redHex; ctx.fillText(qsTr("RED"), channelW * 0.5, 9);
                    ctx.fillStyle = greenHex; ctx.fillText(qsTr("GREEN"), channelW * 1.5, 9);
                    ctx.fillStyle = blueHex; ctx.fillText(qsTr("BLUE"), channelW * 2.5, 9);

                    function renderChannelData(data, offsetX, baseHex) {
                        var chBuckets = [[], [], [], [], [], [], [], []];
                        for (var r = 0; r < 32; r++) {
                            var py = h - 3 - (r + 1) * rowH;
                            for (var c = 0; c < 32; c++) {
                                var val = data[r * 32 + c];
                                if (val > 2) {
                                    var b = Math.min(7, (val * 8) >> 8);
                                    chBuckets[b].push(offsetX + c * colW, py);
                                }
                            }
                        }
                        ctx.fillStyle = baseHex;
                        for (var bi = 0; bi < 8; bi++) {
                            var pts = chBuckets[bi];
                            if (pts.length === 0) continue;
                            ctx.globalAlpha = ((bi + 0.5) / 8.0) * 0.8;
                            ctx.beginPath();
                            for (var pi = 0; pi < pts.length; pi += 2) {
                                ctx.rect(pts[pi], pts[pi + 1], colW, rowH + 0.5);
                            }
                            ctx.fill();
                        }
                        ctx.globalAlpha = 1.0;
                    }

                    renderChannelData(pr, 0, redHex);
                    renderChannelData(pg, channelW, greenHex);
                    renderChannelData(pb, channelW * 2, blueHex);
                }

                // 4. DaVinci Vectorscope with Skin Tone Line (I-Bar)
                function drawVectorscope(ctx, w, h) {
                    var vec = root.histData.vectorscope || [];
                    if (vec.length < 48 * 48) return;
                    var dark = Theme.isDarkTheme;

                    var cx = w / 2;
                    var cy = h / 2;
                    var maxRadius = Math.min(cx, cy) - 8;

                    // Draw outer reticle and target circles
                    ctx.strokeStyle = String(Theme.border);
                    ctx.lineWidth = 1;
                    ctx.beginPath();
                    ctx.arc(cx, cy, maxRadius, 0, 2 * Math.PI);
                    ctx.arc(cx, cy, maxRadius * 0.75, 0, 2 * Math.PI);
                    ctx.arc(cx, cy, maxRadius * 0.35, 0, 2 * Math.PI);
                    ctx.stroke();

                    // Crosshairs
                    ctx.beginPath();
                    ctx.moveTo(cx - maxRadius, cy); ctx.lineTo(cx + maxRadius, cy);
                    ctx.moveTo(cx, cy - maxRadius); ctx.lineTo(cx, cy + maxRadius);
                    ctx.stroke();

                    // Angles are counter-clockwise from +Cb (right), Cr up, as the
                    // grid below is plotted. Skin tones of every complexion fall on the
                    // line at 123°, between red and yellow.
                    function toScreen(angleDeg, radius) {
                        var a = angleDeg * (Math.PI / 180.0);
                        return { x: cx + Math.cos(a) * radius, y: cy - Math.sin(a) * radius };
                    }
                    ctx.strokeStyle = dark ? "rgba(255, 180, 100, 0.75)" : "rgba(190, 95, 25, 0.85)";
                    ctx.lineWidth = 1.5;
                    ctx.beginPath();
                    ctx.moveTo(cx, cy);
                    var skinEnd = toScreen(123.0, maxRadius);
                    ctx.lineTo(skinEnd.x, skinEnd.y);
                    ctx.stroke();

                    ctx.fillStyle = dark ? "rgba(255, 180, 100, 0.85)" : "rgba(190, 95, 25, 0.95)";
                    ctx.font = "" + Theme.px(7) + "px '" + Theme.monoFont + "'";
                    ctx.textAlign = "left";
                    var skinLabel = toScreen(123.0, maxRadius - 14);
                    ctx.fillText(qsTr("SKIN"), skinLabel.x + 4, skinLabel.y);

                    // 75 % colour bars in BT.709 Cb/Cr: angle and distance from the
                    // centre (1.0 = the edge of the grid, Cb or Cr = ±0.5)
                    var targets = [
                        { name: "R", angle: 102.9, dist: 0.769, col: dark ? "#f7768e" : "#d20f39" },
                        { name: "Mg", angle: 49.7, dist: 0.894, col: dark ? "#bb9af7" : "#8839ef" },
                        { name: "B", angle: -5.2, dist: 0.753, col: dark ? "#7aa2f7" : "#1e66f5" },
                        { name: "Cy", angle: -77.1, dist: 0.769, col: dark ? "#7dcfff" : "#04a5e5" },
                        { name: "G", angle: -130.3, dist: 0.894, col: dark ? "#9ece6a" : "#40a02b" },
                        { name: "Yl", angle: 174.8, dist: 0.753, col: dark ? "#e0af68" : "#df8e1d" }
                    ];

                    ctx.lineWidth = 1;
                    for (var t = 0; t < targets.length; t++) {
                        var tg = targets[t];
                        var pt = toScreen(tg.angle, maxRadius * tg.dist);
                        ctx.strokeStyle = tg.col;
                        ctx.strokeRect(pt.x - 3, pt.y - 3, 6, 6);
                        ctx.fillStyle = tg.col;
                        ctx.fillText(tg.name, pt.x + 4, pt.y + 2);
                    }

                    // Plot vectorscope UV / CbCr pixel points batched by alpha bucket
                    var stepU = (maxRadius * 2) / 48.0;
                    var stepV = (maxRadius * 2) / 48.0;
                    var vecBuckets = [[], [], [], [], [], [], [], []];

                    for (var v = 0; v < 48; v++) {
                        var py = cy - maxRadius + v * stepV;
                        for (var u = 0; u < 48; u++) {
                            var val = vec[v * 48 + u];
                            if (val > 4) {
                                var b = Math.min(7, (val * 8) >> 8);
                                vecBuckets[b].push(cx - maxRadius + u * stepU, py);
                            }
                        }
                    }
                    ctx.fillStyle = dark ? "#9ece6a" : "#40a02b";
                    for (var bi = 0; bi < 8; bi++) {
                        var pts = vecBuckets[bi];
                        if (pts.length === 0) continue;
                        ctx.globalAlpha = ((bi + 0.5) / 8.0) * 0.9;
                        ctx.beginPath();
                        for (var pi = 0; pi < pts.length; pi += 2) {
                            ctx.rect(pts[pi], pts[pi + 1], 2.5, 2.5);
                        }
                        ctx.fill();
                    }
                    ctx.globalAlpha = 1.0;
                }
            }
        }
    }

    onHistDataChanged: {
        scopeCanvas.requestPaint();
    }

    // Repaint in the new colours and font when the Omarchy theme or font changes
    Connections {
        target: Theme
        function onIsDarkThemeChanged() { scopeCanvas.requestPaint(); }
        function onBgDarkChanged() { scopeCanvas.requestPaint(); }
        function onBorderChanged() { scopeCanvas.requestPaint(); }
        function onTextMainChanged() { scopeCanvas.requestPaint(); }
        function onTextDimChanged() { scopeCanvas.requestPaint(); }
        function onSystemFontChanged() { scopeCanvas.requestPaint(); }
        function onFontBaseChanged() { scopeCanvas.requestPaint(); }
    }
}
