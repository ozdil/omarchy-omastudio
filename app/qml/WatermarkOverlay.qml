import QtQuick
import QtQuick.Layouts
import OmaStudio.Host

Item {
    id: root
    anchors.fill: parent

    property bool shown: false
    property string watermarkType: "text"
    property string text: "OmaStudio Photography"
    property string logoPath: ""
    property int positionIndex: 8 // 0..8
    property real watermarkOpacity: 0.85
    property int size: 14
    property int margin: 24
    property string colorHex: "#ffffff"
    property bool dropShadow: true
    property real cropX: 0.0
    property real cropY: 0.0
    property real cropW: 1.0
    property real cropH: 1.0

    property var exifMetadata: null

    function getResolvedText() {
        var str = root.text;
        if (root.exifMetadata) {
            var cam = root.exifMetadata.make ? (root.exifMetadata.make + " " + root.exifMetadata.model) : (root.exifMetadata.model || "OmaStudio");
            str = str.replace(/\{camera\}/g, cam);
            str = str.replace(/\{lens\}/g, root.exifMetadata.lens || "");
            str = str.replace(/\{iso\}/g, root.exifMetadata.iso ? ("ISO " + Math.round(root.exifMetadata.iso)) : "");
            str = str.replace(/\{aperture\}/g, root.exifMetadata.aperture ? ("f/" + root.exifMetadata.aperture.toFixed(1)) : "");
            var s = root.exifMetadata.shutter;
            var shutterStr = (s && s > 0.0) ? (s < 1.0 ? ("1/" + Math.round(1.0 / s) + "s") : (s.toFixed(1) + "s")) : "";
            str = str.replace(/\{shutter\}/g, shutterStr);
            str = str.replace(/\{focal\}/g, root.exifMetadata.focal_length ? (Math.round(root.exifMetadata.focal_length) + "mm") : "");
        }
        return str;
    }

    Item {
        id: cropFrame
        x: root.width * root.cropX
        y: root.height * root.cropY
        width: Math.max(1, root.width * root.cropW)
        height: Math.max(1, root.height * root.cropH)

        readonly property real scaleFactor: Math.max(0.25, Math.min(1.0, root.cropW))
        readonly property real scaledMargin: Math.round(root.margin * scaleFactor)

        Item {
            id: watermarkItem
            visible: root.shown && (root.watermarkType === "text" ? root.text.length > 0 : (root.logoPath.length > 0 && Host.isPngFile(root.logoPath)))
            opacity: root.watermarkOpacity

            // 9-Point Placement relative to the active cropped frame
            readonly property int col: root.positionIndex % 3
            readonly property int row: Math.floor(root.positionIndex / 3)
            x: col === 0 ? cropFrame.scaledMargin
               : (col === 1 ? Math.round((cropFrame.width - width) / 2)
               : Math.max(cropFrame.scaledMargin, cropFrame.width - width - cropFrame.scaledMargin))
            y: row === 0 ? cropFrame.scaledMargin
               : (row === 1 ? Math.round((cropFrame.height - height) / 2)
               : Math.max(cropFrame.scaledMargin, cropFrame.height - height - cropFrame.scaledMargin))

            implicitWidth: contentRow.implicitWidth
            implicitHeight: contentRow.implicitHeight

            RowLayout {
                id: contentRow
                spacing: 6

                // Logo Image Mode
                Image {
                    id: logoImage
                    visible: root.shown && root.watermarkType === "logo" && root.logoPath !== "" && Host.isPngFile(root.logoPath)
                    source: logoImage.visible ? Host.localFileUrl(root.logoPath) : ""
                    fillMode: Image.PreserveAspectFit
                    Layout.preferredHeight: Math.max(8, Math.round(root.size * 2 * cropFrame.scaleFactor))
                    sourceSize: Qt.size(512, 512)
                    asynchronous: true
                    mipmap: true
                }

            // Text Mode
            Item {
                visible: root.watermarkType === "text"
                implicitWidth: mainText.implicitWidth
                implicitHeight: mainText.implicitHeight

                // Drop-Shadow layer
                Text {
                    id: shadowText
                    visible: root.dropShadow
                    x: 1.5
                    y: 1.5
                    text: root.getResolvedText()
                    textFormat: Text.PlainText
                    font.family: Theme.fontFamily
                    font.pixelSize: root.size
                    font.weight: Font.DemiBold
                    color: "#11111b"
                }

                // Main Foreground Text
                Text {
                    id: mainText
                    text: root.getResolvedText()
                    textFormat: Text.PlainText
                    font.family: Theme.fontFamily
                    font.pixelSize: Math.max(8, Math.round(root.size * cropFrame.scaleFactor))
                    font.weight: Font.DemiBold
                    color: root.colorHex
                }
            }
        }
        }
    }
}
