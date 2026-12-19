import QtQuick
import QtQuick.Layouts
import QtQuick.Controls
import QtQuick.Dialogs
import OmaStudio.Host

Rectangle {
    id: root
    // Inside a panel section, which shows the title
    property bool embedded: false
    Layout.fillWidth: true
    implicitHeight: mainCol.implicitHeight + 16
    radius: Theme.radiusMd
    color: Theme.bgSurface
    border.color: Theme.border
    border.width: 1

    property bool watermarkEnabled: false
    property string watermarkType: "text" // "text" or "logo"
    property string text: "OmaStudio Photography"
    property string logoPath: ""
    property int positionIndex: 8 // 0..8 (bottom-right default)
    property real watermarkOpacity: 0.85
    property int size: 14
    property int margin: 24
    property string colorHex: "#ffffff"
    property bool dropShadow: true

    signal watermarkChanged(var options)

    function emitWith(patch) {
        var opts = {
            "enabled": root.watermarkEnabled,
            "watermark_type": root.watermarkType,
            "text": root.text,
            "logo_path": root.logoPath ? root.logoPath : null,
            "position_index": root.positionIndex,
            "opacity": root.watermarkOpacity,
            "size": root.size,
            "margin": root.margin,
            "color": root.colorHex,
            "drop_shadow": root.dropShadow
        };
        if (patch) {
            for (var k in patch) opts[k] = patch[k];
        }
        root.watermarkChanged(opts);
    }

    ColumnLayout {
        id: mainCol
        anchors.fill: parent
        anchors.margins: 10
        spacing: 10

        // Header & Enable Toggle
        RowLayout {
            Layout.fillWidth: true
            spacing: 6

            Text {
                id: wmHeader
                visible: !root.embedded
                text: qsTr("Watermark")
                textFormat: Text.PlainText
                font.family: Theme.fontFamily
                font.pixelSize: Theme.px(10)
                font.weight: Font.DemiBold
                font.letterSpacing: 1
                color: Theme.textDim
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                elide: Text.ElideRight
            }

            Text {
                id: wmEmbedLabel
                visible: root.embedded
                text: qsTr("Add a watermark")
                textFormat: Text.PlainText
                font.family: Theme.fontFamily
                font.pixelSize: Theme.px(11)
                color: Theme.textMain
                Layout.fillWidth: true
            }

            CustomSwitch {
                checked: root.watermarkEnabled
                accessibleName: root.embedded ? wmEmbedLabel.text : wmHeader.text
                activeColor: Theme.accent
                onToggled: function(isChecked) {
                    root.emitWith({ "enabled": isChecked });
                }
            }
        }

        // Expanded Configuration Options (Visible when enabled)
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 10
            visible: root.watermarkEnabled

            // Mode Selector: Text vs Logo
            RowLayout {
                Layout.fillWidth: true
                spacing: 6

                Rectangle {
                    Layout.fillWidth: true
                    Layout.minimumWidth: 0
                    implicitHeight: Theme.sp(28)
                    radius: Theme.radiusSm
                    color: root.watermarkType === "text" ? Theme.controlFill("selected") : Theme.controlFill("normal")
                    border.color: root.watermarkType === "text" ? "transparent" : Theme.controlBorder("normal")
                    border.width: 1

                    Text {
                        id: textModeLabel
                        anchors.centerIn: parent
                        width: parent.width - 12
                        horizontalAlignment: Text.AlignHCenter
                        text: qsTr("Text / EXIF Tag")
                        textFormat: Text.PlainText
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.px(9)
                        font.weight: root.watermarkType === "text" ? Font.Bold : Font.Normal
                        color: root.watermarkType === "text" ? Theme.selectedText : Theme.textMain
                        elide: Text.ElideRight
                    }

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.emitWith({ "watermark_type": "text" })
                    }
                    KeyFocus {
                        name: textModeLabel.text
                        checkable: true
                        checked: root.watermarkType === "text"
                        onActivated: root.emitWith({ "watermark_type": "text" })
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.minimumWidth: 0
                    implicitHeight: Theme.sp(28)
                    radius: Theme.radiusSm
                    color: root.watermarkType === "logo" ? Theme.controlFill("selected") : Theme.controlFill("normal")
                    border.color: root.watermarkType === "logo" ? "transparent" : Theme.controlBorder("normal")
                    border.width: 1

                    Text {
                        id: logoModeLabel
                        anchors.centerIn: parent
                        width: parent.width - 12
                        horizontalAlignment: Text.AlignHCenter
                        text: qsTr("Custom Logo PNG")
                        textFormat: Text.PlainText
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.px(9)
                        font.weight: root.watermarkType === "logo" ? Font.Bold : Font.Normal
                        color: root.watermarkType === "logo" ? Theme.selectedText : Theme.textMain
                        elide: Text.ElideRight
                    }

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.emitWith({ "watermark_type": "logo" })
                    }
                    KeyFocus {
                        name: logoModeLabel.text
                        checkable: true
                        checked: root.watermarkType === "logo"
                        onActivated: root.emitWith({ "watermark_type": "logo" })
                    }
                }
            }

            // Text / EXIF Template Input
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 4
                visible: root.watermarkType === "text"

                Text {
                    text: qsTr("Text or template")
                    textFormat: Text.PlainText
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.px(9)
                    color: Theme.textDim
                }

                Rectangle {
                    Layout.fillWidth: true
                    implicitHeight: Theme.sp(28)
                    radius: Theme.radiusSm
                    color: Theme.bgCard
                    border.color: Theme.border
                    border.width: 1

                    // TextEdit-based bounded input: unlike TextInput it does not read the
                    // full foreign clipboard text on every selection change; paste is
                    // routed through Host.clipboardTextBounded (4 KiB bounded QClipboard read).
                    BoundedTextInput {
                        id: textInput
                        anchors.fill: parent
                        anchors.margins: 6
                        verticalAlignment: TextEdit.AlignVCenter
                        maxLength: 512
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.px(10)
                        color: Theme.textMain
                        placeholderTextColor: Theme.textDim
                        onEditingFinished: root.emitWith({ "text": text })
                        onAccepted: root.emitWith({ "text": text })
                        Binding {
                            target: textInput
                            property: "text"
                            value: root.text
                            when: !textInput.activeFocus
                        }
                    }
                }

                // Quick EXIF Template Chips (Multi-row Grid to prevent right boundary overflow)
                GridLayout {
                    Layout.fillWidth: true
                    columns: 2
                    rowSpacing: 4
                    columnSpacing: 4

                    Repeater {
                        model: [
                            "{camera} | {lens}",
                            "{aperture} {shutter} {iso}",
                            "(c) OmaStudio",
                            "{lens} @ {aperture}"
                        ]

                        delegate: Rectangle {
                            required property string modelData
                            Layout.fillWidth: true
                            Layout.minimumWidth: 0
                            implicitHeight: Theme.sp(22)
                            radius: Theme.r(3)
                            color: Theme.bgCard
                            border.color: Theme.border

                            Text {
                                anchors.centerIn: parent
                                width: parent.width - 8
                                horizontalAlignment: Text.AlignHCenter
                                text: modelData
                                textFormat: Text.PlainText
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.px(8)
                                color: Theme.textMuted
                                elide: Text.ElideRight
                            }

                            MouseArea {
                                anchors.fill: parent
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.emitWith({ "text": modelData })
                            }
                            KeyFocus {
                                name: modelData
                                onActivated: root.emitWith({ "text": modelData })
                            }
                        }
                    }
                }
            }

            // Logo File Path Input
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 4
                visible: root.watermarkType === "logo"

                Text {
                    text: qsTr("Logo file (PNG)")
                    textFormat: Text.PlainText
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.px(9)
                    color: Theme.textDim
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 6

                    Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: Theme.sp(28)
                        radius: Theme.radiusSm
                        color: Theme.bgCard
                        border.color: Theme.border
                        border.width: 1

                        // TextEdit-based bounded input: unlike TextInput it does not read the
                        // full foreign clipboard text on every selection change; paste is
                        // routed through Host.clipboardTextBounded (4 KiB bounded QClipboard read).
                        BoundedTextInput {
                            id: logoInput
                            anchors.fill: parent
                            anchors.margins: 6
                            verticalAlignment: TextEdit.AlignVCenter
                            maxLength: 4096
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.px(10)
                            color: Theme.textMain
                            placeholderTextColor: Theme.textDim
                            onEditingFinished: root.emitWith({ "logo_path": text ? text : null })
                            onAccepted: root.emitWith({ "logo_path": text ? text : null })
                            Binding {
                                target: logoInput
                                property: "text"
                                value: root.logoPath
                                when: !logoInput.activeFocus
                            }
                        }
                    }

                    OmaButton {
                        implicitHeight: Theme.sp(28)
                        text: qsTr("Choose…")
                        onClicked: logoFileDialog.open()
                    }
                }

                FileDialog {
                    id: logoFileDialog
                    title: qsTr("Choose Watermark PNG")
                    nameFilters: ["PNG (*.png *.PNG)"]
                    onAccepted: {
                        var p = Host.localPath(selectedFile);
                        if (p !== "" && Host.isPngFile(p)) {
                            root.emitWith({ "logo_path": p });
                        }
                    }
                }
            }

            // 9-Point Grid Alignment & Parameters
            RowLayout {
                Layout.fillWidth: true
                spacing: 12

                // 3x3 Grid
                ColumnLayout {
                    spacing: 4
                    Text {
                        id: posLabel
                        text: qsTr("Position")
                        textFormat: Text.PlainText
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.px(9)
                        color: Theme.textDim
                    }

                    GridLayout {
                        LayoutMirroring.enabled: false
                        LayoutMirroring.childrenInherit: true
                        columns: 3
                        rowSpacing: 3
                        columnSpacing: 3

                        Repeater {
                            model: 9
                            delegate: Rectangle {
                                required property int index
                                width: 22
                                height: 22
                                radius: Theme.r(3)
                                color: root.positionIndex === index ? Theme.controlFill("selected") : Theme.controlFill("normal")
                                border.color: root.positionIndex === index ? "transparent" : Theme.controlBorder("normal")
                                border.width: 1

                                Rectangle {
                                    anchors.centerIn: parent
                                    width: 4
                                    height: 4
                                    radius: Theme.r(2)
                                    color: root.positionIndex === index ? Theme.selectedText : Theme.textDim
                                }

                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: root.emitWith({ "position_index": index })
                                }
                                KeyFocus {
                                    name: posLabel.text + " " + (index + 1)
                                    checkable: true
                                    checked: root.positionIndex === index
                                    onActivated: root.emitWith({ "position_index": index })
                                }
                            }
                        }
                    }
                }

                // Drop-Shadow & Color Hex
                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.minimumWidth: 0
                    spacing: 6

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 4
                        Text {
                            id: dropShadowLabel
                            text: qsTr("Drop Shadow")
                            textFormat: Text.PlainText
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.px(9)
                            color: Theme.textMain
                            Layout.fillWidth: true
                            Layout.minimumWidth: 0
                            elide: Text.ElideRight
                        }
                        CustomSwitch {
                            Layout.alignment: Qt.AlignVCenter | Qt.AlignRight
                            Layout.preferredWidth: 36
                            Layout.preferredHeight: Theme.sp(20)
                            checked: root.dropShadow
                            accessibleName: dropShadowLabel.text
                            activeColor: Theme.accent
                            onToggled: function(isChecked) {
                                root.emitWith({ "drop_shadow": isChecked });
                            }
                        }
                    }

                    // Quick Color Palette
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 6
                        Repeater {
                            model: ["#ffffff", "#c0caf5", "#e0af68", "#f7768e", "#16161e"]
                            delegate: Rectangle {
                                required property string modelData
                                width: 18
                                height: 18
                                radius: 9
                                color: modelData
                                border.color: root.colorHex === modelData ? Theme.textMain : Theme.controlBorder("normal")
                                border.width: root.colorHex === modelData ? 2 : 1

                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: root.emitWith({ "color": modelData })
                                }
                                KeyFocus {
                                    name: modelData
                                    checkable: true
                                    checked: root.colorHex === modelData
                                    onActivated: root.emitWith({ "color": modelData })
                                }
                            }
                        }
                    }
                }
            }

            // Opacity & Size Sliders
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 6

                // Opacity
                RowLayout {
                    Layout.fillWidth: true
                    Text {
                        text: qsTr("Opacity")
                        textFormat: Text.PlainText
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.px(9)
                        color: Theme.textDim
                        Layout.fillWidth: true
                    }
                    Text {
                        text: Math.round(root.watermarkOpacity * 100) + "%"
                        textFormat: Text.PlainText
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.px(9)
                        font.weight: Font.Bold
                        color: Theme.accent
                    }
                }

                Slider {
                    id: opSlider
                    Layout.fillWidth: true
                    from: 0.1
                    to: 1.0
                    value: root.watermarkOpacity
                    stepSize: 0.05

                    background: Rectangle {
                        x: opSlider.leftPadding
                        y: opSlider.topPadding + opSlider.availableHeight / 2 - height / 2
                        implicitWidth: 200
                        implicitHeight: 3
                        width: opSlider.availableWidth
                        height: implicitHeight
                        radius: Theme.r(1.5)
                        color: Qt.rgba(Theme.textMain.r, Theme.textMain.g, Theme.textMain.b, 0.12)

                        Rectangle {
                            width: opSlider.visualPosition * parent.width
                            height: parent.height
                            color: Theme.accent
                            radius: Theme.r(1.5)
                        }
                    }

                    handle: Rectangle {
                        x: opSlider.leftPadding + opSlider.visualPosition * (opSlider.availableWidth - width)
                        y: opSlider.topPadding + opSlider.availableHeight / 2 - height / 2
                        implicitWidth: 12
                        implicitHeight: 12
                        radius: Theme.r(6)
                        color: opSlider.pressed ? Theme.accent : (opSlider.hovered ? Theme.accentHover : Theme.textMain)
                        border.color: Theme.bgDark
                        border.width: 1.5
                        Behavior on color { ColorAnimation { duration: Theme.duration(100) } }
                    }

                    onMoved: root.emitWith({ "opacity": opSlider.value })
                }

                Binding {
                    target: opSlider
                    property: "value"
                    value: root.watermarkOpacity
                    when: !opSlider.pressed
                }

                // Size
                RowLayout {
                    Layout.fillWidth: true
                    Text {
                        text: qsTr("Size")
                        textFormat: Text.PlainText
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.px(9)
                        color: Theme.textDim
                        Layout.fillWidth: true
                    }
                    Text {
                        text: root.size + "px"
                        textFormat: Text.PlainText
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.px(9)
                        font.weight: Font.Bold
                        color: Theme.accent
                    }
                }

                Slider {
                    id: szSlider
                    Layout.fillWidth: true
                    from: 8
                    to: 32
                    value: root.size
                    stepSize: 1

                    background: Rectangle {
                        x: szSlider.leftPadding
                        y: szSlider.topPadding + szSlider.availableHeight / 2 - height / 2
                        implicitWidth: 200
                        implicitHeight: 3
                        width: szSlider.availableWidth
                        height: implicitHeight
                        radius: Theme.r(1.5)
                        color: Qt.rgba(Theme.textMain.r, Theme.textMain.g, Theme.textMain.b, 0.12)

                        Rectangle {
                            width: szSlider.visualPosition * parent.width
                            height: parent.height
                            color: Theme.accent
                            radius: Theme.r(1.5)
                        }
                    }

                    handle: Rectangle {
                        x: szSlider.leftPadding + szSlider.visualPosition * (szSlider.availableWidth - width)
                        y: szSlider.topPadding + szSlider.availableHeight / 2 - height / 2
                        implicitWidth: 12
                        implicitHeight: 12
                        radius: Theme.r(6)
                        color: szSlider.pressed ? Theme.accent : (szSlider.hovered ? Theme.accentHover : Theme.textMain)
                        border.color: Theme.bgDark
                        border.width: 1.5
                        Behavior on color { ColorAnimation { duration: Theme.duration(100) } }
                    }

                    onMoved: root.emitWith({ "size": Math.round(szSlider.value) })
                }

                Binding {
                    target: szSlider
                    property: "value"
                    value: root.size
                    when: !szSlider.pressed
                }
            }
        }
    }
}
