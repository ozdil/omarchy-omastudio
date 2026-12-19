import QtQuick
import QtQuick.Layouts
import QtQuick.Controls
import OmaStudio.Host

Rectangle {
    id: root
    implicitHeight: 110
    color: Theme.bgDark
    border.color: Theme.border
    border.width: 1

    property var photoList: []
    property string activePhotoPath: ""
    property var selectedPaths: []
    // Selections from a previous folder must not leak into batch export
    onPhotoListChanged: selectedPaths = []
    property bool isCatalogMode: false
    property string currentFolder: "~/Pictures"
    property bool isDownloadingRemote: false
    // The photo being downloaded from a cloud account (its cache path)
    property string downloadingPath: ""
    // Connected cloud accounts [{ id, label, user }]; the open one ("" when browsing
    // local folders or the catalogue) and the folder inside it
    property var cloudAccounts: []
    property string cloudAccount: ""
    property string cloudPath: ""
    readonly property string cloudLabel: {
        for (var i = 0; i < cloudAccounts.length; i++)
            if (cloudAccounts[i].id === cloudAccount) return cloudAccounts[i].label;
        return "";
    }
    property bool isListingFolder: false
    property int activeRating: 0
    property string activeFlag: "none"
    property string catalogSearch: ""
    property int catalogMinRating: 0
    property string catalogFlag: ""

    signal selectPhoto(string path, bool isRemote)
    signal navigateFolder(string remotePath)
    signal parentFolderRequested()
    signal refreshRequested()
    signal switchSource(bool isCatalog)
    signal batchExportRequested()
    signal connectRequested()
    signal openCloudAccount(string account)
    signal catalogFilterChanged(string search, int minRating, string flag)

    Timer {
        id: catalogSearchTimer
        interval: 250
        repeat: false
        onTriggered: root.catalogFilterChanged(root.catalogSearch, root.catalogMinRating, root.catalogFlag)
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 6
        spacing: 6

        // Source Switcher & Path Bar
        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            // Sources: local folders, the catalog, then each connected cloud account
            OmaButton {
                implicitHeight: Theme.sp(20)
                icon: Theme.iconFolder
                text: qsTr("Folders")
                checkable: true
                checked: !root.isCatalogMode && root.cloudAccount === ""
                onClicked: {
                    if (root.isCatalogMode || root.cloudAccount !== "") {
                        root.isCatalogMode = false
                        root.switchSource(false)
                    }
                }
            }
            OmaButton {
                implicitHeight: Theme.sp(20)
                icon: "\uf02d"
                text: qsTr("Catalog")
                checkable: true
                checked: root.isCatalogMode
                onClicked: {
                    if (!root.isCatalogMode) {
                        root.isCatalogMode = true
                        root.switchSource(true)
                    }
                }
            }
            Repeater {
                model: root.cloudAccounts
                delegate: OmaButton {
                    required property var modelData
                    implicitHeight: Theme.sp(20)
                    icon: Theme.iconCloud
                    text: modelData.label
                    tip: modelData.user || ""
                    checkable: true
                    checked: !root.isCatalogMode && root.cloudAccount === modelData.id
                    onClicked: {
                        root.isCatalogMode = false
                        root.openCloudAccount(modelData.id)
                    }
                }
            }
            OmaButton {
                implicitHeight: Theme.sp(20)
                icon: "\uf067"
                text: qsTr("Connect")
                tip: qsTr("Connect Google Drive, OneDrive, Dropbox, GitHub and other accounts")
                onClicked: root.connectRequested()
            }

            OmaButton {
                visible: !root.isCatalogMode && (root.cloudAccount !== "" ? root.cloudPath !== "" : root.currentFolder !== "/")
                implicitHeight: Theme.sp(20)
                icon: Theme.iconArrowUp
                text: qsTr("Up")
                onClicked: root.parentFolderRequested()
            }

            Text {
                text: root.isCatalogMode ? qsTr("Studio Catalog")
                    : root.cloudAccount !== "" ? root.cloudLabel + ":/" + root.cloudPath
                    : root.currentFolder
                textFormat: Text.PlainText
                font.pixelSize: Theme.px(10)
                font.family: Theme.monoFont
                color: Theme.textDim
                elide: Text.ElideMiddle
                Layout.fillWidth: !root.isCatalogMode
            }

            // Studio Catalog search, minimum star rating, and Pick flag filters
            RowLayout {
                visible: root.isCatalogMode
                Layout.fillWidth: true
                spacing: 4

                Rectangle {
                    Layout.fillWidth: true
                    Layout.minimumWidth: Theme.px(90)
                    Layout.maximumWidth: Theme.px(220)
                    implicitHeight: Theme.sp(20)
                    radius: Theme.r(4)
                    color: Theme.bgCard
                    border.color: catalogSearchInput.activeFocus ? Theme.accent : Theme.border
                    border.width: 1

                    BoundedTextInput {
                        id: catalogSearchInput
                        anchors.fill: parent
                        anchors.leftMargin: 6
                        anchors.rightMargin: 6
                        verticalAlignment: TextEdit.AlignVCenter
                        maxLength: 120
                        font.pixelSize: Theme.px(9)
                        color: Theme.textMain
                        placeholderText: qsTr("Search catalog…")
                        placeholderTextColor: Theme.textDim
                        onTextChanged: {
                            if (root.catalogSearch !== text) {
                                root.catalogSearch = text;
                                catalogSearchTimer.restart();
                            }
                        }
                        onAccepted: {
                            catalogSearchTimer.stop();
                            root.catalogSearch = text;
                            root.catalogFilterChanged(root.catalogSearch, root.catalogMinRating, root.catalogFlag);
                        }
                        onEditingFinished: {
                            catalogSearchTimer.stop();
                            root.catalogSearch = text;
                            root.catalogFilterChanged(root.catalogSearch, root.catalogMinRating, root.catalogFlag);
                        }
                    }
                }

                OmaButton {
                    implicitHeight: Theme.sp(20)
                    text: root.catalogMinRating > 0 ? (root.catalogMinRating + "★+") : qsTr("All")
                    tip: qsTr("Minimum star rating")
                    checkable: true
                    checked: root.catalogMinRating > 0
                    onClicked: {
                        root.catalogMinRating = (root.catalogMinRating + 1) % 6;
                        root.catalogFilterChanged(root.catalogSearch, root.catalogMinRating, root.catalogFlag);
                    }
                }

                OmaButton {
                    implicitHeight: Theme.sp(20)
                    text: qsTr("Picked")
                    checkable: true
                    checked: root.catalogFlag === "pick"
                    onClicked: {
                        root.catalogFlag = root.catalogFlag === "pick" ? "" : "pick";
                        root.catalogFilterChanged(root.catalogSearch, root.catalogMinRating, root.catalogFlag);
                    }
                }

                Item { Layout.fillWidth: true }
            }

            // Scanning / Listing Folder Spinner / Badge
            Rectangle {
                visible: root.isListingFolder
                implicitWidth: listRow.implicitWidth + 12
                implicitHeight: Theme.sp(22)
                radius: Theme.r(4)
                color: Qt.rgba(Theme.accentYellow.r, Theme.accentYellow.g, Theme.accentYellow.b, 0.2)
                border.color: Theme.accentYellow
                border.width: 1

                RowLayout {
                    id: listRow
                    anchors.centerIn: parent
                    spacing: 6
                    Text {
                        text: Theme.iconRefresh
                        font.family: Theme.iconFont
                        font.pixelSize: Theme.px(10)
                        color: Theme.accentYellow
                        transformOrigin: Item.Center
                        RotationAnimator on rotation {
                            from: 0
                            to: 360
                            duration: Theme.duration(1000)
                            loops: Animation.Infinite
                            running: root.isListingFolder && !Theme.reduceMotion
                        }
                    }
                    Text {
                        font.family: Theme.fontFamily
                        text: root.isCatalogMode ? qsTr("Scanning Catalog...") : qsTr("Scanning Folder...")
                        textFormat: Text.PlainText
                        font.pixelSize: Theme.px(9)
                        font.weight: Font.Bold
                        color: Theme.accentYellow
                    }
                }
            }

            // Downloading Spinner / Badge
            Rectangle {
                visible: root.isDownloadingRemote
                implicitWidth: dlRow.implicitWidth + 12
                implicitHeight: Theme.sp(22)
                radius: Theme.r(4)
                color: Qt.rgba(Theme.accentCyan.r, Theme.accentCyan.g, Theme.accentCyan.b, 0.2)
                border.color: Theme.accentCyan
                border.width: 1

                RowLayout {
                    id: dlRow
                    anchors.centerIn: parent
                    spacing: 6
                    Text {
                        text: Theme.iconRefresh
                        font.family: Theme.iconFont
                        font.pixelSize: Theme.px(10)
                        color: Theme.accentCyan
                        transformOrigin: Item.Center
                        RotationAnimator on rotation {
                            from: 0
                            to: 360
                            duration: Theme.duration(1000)
                            loops: Animation.Infinite
                            running: root.isDownloadingRemote && !Theme.reduceMotion
                        }
                    }
                    Text {
                        font.family: Theme.fontFamily
                        text: qsTr("Downloading RAW...")
                        textFormat: Text.PlainText
                        font.pixelSize: Theme.px(9)
                        font.weight: Font.Bold
                        color: Theme.accentCyan
                    }
                }
            }

            // Batch Export Button
            Rectangle {
                visible: root.selectedPaths.length > 1
                implicitWidth: batchExportRow.implicitWidth + 14
                implicitHeight: Theme.sp(22)
                radius: Theme.r(4)
                color: Theme.accent
                border.color: Theme.accent

                RowLayout {
                    id: batchExportRow
                    anchors.centerIn: parent
                    spacing: 5
                    Text {
                        text: Theme.iconExport
                        font.family: Theme.iconFont
                        font.pixelSize: Theme.px(10)
                        color: Theme.accentText
                    }
                    Text {
                        font.family: Theme.fontFamily
                        text: qsTr("Batch (%1)").arg(root.selectedPaths.length)
                        textFormat: Text.PlainText
                        font.pixelSize: Theme.px(9)
                        font.weight: Font.Bold
                        color: Theme.accentText
                    }
                }

                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.batchExportRequested()
                }
            }

            Rectangle {
                implicitWidth: 22
                implicitHeight: 22
                radius: Theme.r(4)
                color: Theme.bgCard
                border.color: Theme.border
                Text {
                    anchors.centerIn: parent
                    text: Theme.iconRefresh
                    font.family: Theme.iconFont
                    font.pixelSize: Theme.px(10)
                    color: Theme.textMuted
                }
                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.refreshRequested()
                }
            }
        }

        // Horizontal Thumbnail Strip or Empty State
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            // Empty state notice
            Rectangle {
                anchors.fill: parent
                visible: (!root.photoList || root.photoList.length === 0) && !root.isListingFolder
                color: "transparent"

                RowLayout {
                    anchors.centerIn: parent
                    spacing: 8
                    Text {
                        text: root.isCatalogMode ? (Theme.iconLayers || Theme.iconFolder) : Theme.iconFolder
                        font.family: Theme.iconFont
                        font.pixelSize: Theme.px(14)
                        color: Theme.textDim
                    }
                    Text {
                        text: root.isCatalogMode ? qsTr("No photos found in Studio Catalog.")
                            : root.cloudAccount !== "" ? qsTr("No folders or photos here.")
                            : qsTr("No photos found in this directory.")
                        textFormat: Text.PlainText
                        font.pixelSize: Theme.px(10)
                        font.family: Theme.monoFont
                        color: Theme.textDim
                    }
                }
            }

            ListView {
                id: listView
                anchors.fill: parent
                orientation: ListView.Horizontal
                spacing: 8
                clip: true
                model: root.photoList

            WheelHandler {
                id: filmstripWheel
                target: null
                onWheel: function(event) {
                    var delta = event.angleDelta.y !== 0 ? event.angleDelta.y : (event.pixelDelta.y !== 0 ? event.pixelDelta.y : (event.angleDelta.x !== 0 ? event.angleDelta.x : event.pixelDelta.x));
                    listView.contentX = Math.max(0, Math.min(Math.max(0, listView.contentWidth - listView.width), listView.contentX - delta));
                    event.accepted = true;
                }
            }

            delegate: Rectangle {
                readonly property bool isSelected: root.selectedPaths.indexOf(modelData.path) !== -1 || root.activePhotoPath === modelData.path
                width: 90
                height: listView.height
                radius: Theme.radiusSm
                color: isSelected ? Theme.controlFill("selected") : Theme.bgCard
                border.color: isSelected ? "transparent" : Theme.controlBorder("normal")
                border.width: isSelected ? 2 : 1

                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 4
                    spacing: 2

                    // Card Content: Folder or RAW Photo
                    Rectangle {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        radius: Theme.r(4)
                        color: modelData.is_dir ? Theme.bgSurface : Theme.bgDark
                        clip: true

                        // If Folder: Show Folder Glyph
                        Item {
                            anchors.fill: parent
                            visible: modelData.is_dir === true

                            ColumnLayout {
                                anchors.centerIn: parent
                                spacing: 4
                                Text {
                                    text: Theme.iconFolder
                                    font.family: Theme.iconFont
                                    font.pixelSize: Theme.px(22)
                                    color: Theme.accentCyan
                                    Layout.alignment: Qt.AlignHCenter
                                }
                            }

                        }

                        // If Photo: Show Thumbnail or Cloud Placeholder
                        Item {
                            anchors.fill: parent
                            visible: !modelData.is_dir

                            // Fallback / Placeholder when thumbnail is not yet cached locally
                            Rectangle {
                                anchors.fill: parent
                                color: Theme.bgSurface
                                visible: !modelData.thumbnail || modelData.thumbnail === ""

                                ColumnLayout {
                                    anchors.centerIn: parent
                                    spacing: 4
                                    Text {
                                        text: root.isDownloadingRemote && root.downloadingPath === modelData.path ? Theme.iconRefresh : Theme.iconImage
                                        font.family: Theme.iconFont
                                        font.pixelSize: Theme.px(18)
                                        color: root.activePhotoPath === modelData.path ? Theme.accent : Theme.textDim
                                        Layout.alignment: Qt.AlignHCenter
                                    }
                                    Text {
                                        text: root.isDownloadingRemote && root.downloadingPath === modelData.path ? qsTr("Downloading") : (modelData.is_remote ? qsTr("Remote") : qsTr("No preview"))
                                        textFormat: Text.PlainText
                                        font.pixelSize: Theme.px(7)
                                        font.weight: Font.Bold
                                        font.family: Theme.monoFont
                                        color: Theme.textDim
                                        Layout.alignment: Qt.AlignHCenter
                                    }
                                }
                            }

                            Image {
                                anchors.fill: parent
                                fillMode: Image.PreserveAspectCrop
                                source: (modelData.thumbnail && modelData.thumbnail !== "") ? Host.localFileUrl(modelData.thumbnail) : ""
                                sourceSize: Qt.size(180, 140)
                                asynchronous: true
                                cache: true
                                visible: modelData.thumbnail && modelData.thumbnail !== ""
                            }

                            // Downloading Spinner Overlay on Active Remote Card
                            Rectangle {
                                anchors.fill: parent
                                color: Qt.rgba(0, 0, 0, 0.65)
                                visible: root.isDownloadingRemote && root.downloadingPath === modelData.path

                                ColumnLayout {
                                    anchors.centerIn: parent
                                    spacing: 2
                                    Text {
                                        text: Theme.iconRefresh
                                        font.family: Theme.iconFont
                                        font.pixelSize: Theme.px(14)
                                        color: Theme.accentCyan
                                        Layout.alignment: Qt.AlignHCenter
                                    }
                                    Text {
                                        text: qsTr("Loading...")
                                        textFormat: Text.PlainText
                                        font.pixelSize: Theme.px(8)
                                        font.family: Theme.monoFont
                                        color: Theme.accentCyan
                                        Layout.alignment: Qt.AlignHCenter
                                    }
                                }
                            }

                            // Format Badge (RAF, NEF, CR3, etc.)
                            Rectangle {
                                anchors.top: parent.top
                                anchors.right: parent.right
                                anchors.margins: 2
                                width: fmtText.implicitWidth + 6
                                height: Theme.px(10) + 4
                                radius: Theme.r(3)
                                color: Qt.rgba(0, 0, 0, 0.75)

                                Text {
                                    font.family: Theme.fontFamily
                                    id: fmtText
                                    anchors.centerIn: parent
                                    text: {
                                        var parts = String(modelData.name || "").split(".");
                                        return parts.length > 1 ? parts[parts.length - 1].toUpperCase() : "RAW";
                                    }
                                    textFormat: Text.PlainText
                                    font.pixelSize: Theme.px(8)
                                    font.weight: Font.Bold
                                    color: Theme.accentYellow
                                }
                            }

                            // Rating Stars & Pick/Reject Flag Badges (Lightroom Culling Overlay)
                            RowLayout {
                                id: cullingOverlay
                                readonly property int itemRating: (root.activePhotoPath === modelData.path) ? root.activeRating : (modelData.rating || 0)
                                readonly property string itemFlag: (root.activePhotoPath === modelData.path) ? root.activeFlag : (modelData.flag || "none")
                                anchors.bottom: parent.bottom
                                anchors.left: parent.left
                                anchors.margins: 3
                                spacing: 2
                                visible: !modelData.is_dir && (itemRating > 0 || itemFlag !== "none")

                                Rectangle {
                                    visible: cullingOverlay.itemFlag === "pick"
                                    implicitWidth: 14
                                    implicitHeight: 14
                                    radius: Theme.r(2)
                                    color: Theme.accentGreen
                                    Text {
                                        font.family: Theme.fontFamily
                                        anchors.centerIn: parent
                                        text: qsTr("P", "pick flag, first letter of Pick")
                                        textFormat: Text.PlainText
                                        font.pixelSize: Theme.px(8)
                                        font.weight: Font.Bold
                                        color: Theme.onColor(Theme.accentGreen)
                                    }
                                }

                                Rectangle {
                                    visible: cullingOverlay.itemFlag === "reject"
                                    implicitWidth: 14
                                    implicitHeight: 14
                                    radius: Theme.r(2)
                                    color: Theme.urgent
                                    Text {
                                        font.family: Theme.fontFamily
                                        anchors.centerIn: parent
                                        text: "X"
                                        textFormat: Text.PlainText
                                        font.pixelSize: Theme.px(8)
                                        font.weight: Font.Bold
                                        color: Theme.onColor(Theme.urgent)
                                    }
                                }

                                Rectangle {
                                    visible: cullingOverlay.itemRating > 0
                                    implicitWidth: starsText.implicitWidth + 6
                                    implicitHeight: 14
                                    radius: Theme.r(2)
                                    color: Qt.rgba(0, 0, 0, 0.75)
                                    Text {
                                        id: starsText
                                        anchors.centerIn: parent
                                        text: Theme.iconStar.repeat(Math.max(0, Math.min(5, cullingOverlay.itemRating)))
                                        textFormat: Text.PlainText
                                        font.family: Theme.iconFont
                                        font.pixelSize: Theme.px(8)
                                        color: Theme.accentYellow
                                    }
                                }
                            }
                        }
                    }

                    // Filename or Folder name
                    Text {
                        text: modelData.name || ""
                        textFormat: Text.PlainText
                        font.pixelSize: Theme.px(9)
                        font.family: Theme.monoFont
                        color: root.activePhotoPath === modelData.path ? Theme.accent : (modelData.is_dir ? Theme.accentCyan : Theme.textMuted)
                        elide: Text.ElideRight
                        Layout.fillWidth: true
                        horizontalAlignment: Text.AlignHCenter
                    }
                }

                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    hoverEnabled: true
                    onClicked: function(mouse) {
                        if (modelData.is_dir) {
                            root.navigateFolder(modelData.path);
                        } else if (modelData.is_remote && (mouse.modifiers & (Qt.ControlModifier | Qt.ShiftModifier)) === 0) {
                            root.selectedPaths = [modelData.path];
                            root.selectPhoto(modelData.path, true);
                        } else {
                            if (mouse.modifiers & Qt.ControlModifier) {
                                // The open photo is drawn as selected even when selectedPaths is empty
                                var sList = root.selectedPaths.length
                                    ? root.selectedPaths.slice()
                                    : (root.activePhotoPath ? [root.activePhotoPath] : []);
                                var idx = sList.indexOf(modelData.path);
                                if (idx !== -1) {
                                    sList.splice(idx, 1);
                                } else {
                                    sList.push(modelData.path);
                                }
                                root.selectedPaths = sList;
                            } else if (mouse.modifiers & Qt.ShiftModifier) {
                                // Select the whole range between the open photo and the clicked one
                                var anchorIdx = -1;
                                for (var a = 0; a < root.photoList.length; a++) {
                                    if (root.photoList[a].path === root.activePhotoPath) { anchorIdx = a; break; }
                                }
                                if (anchorIdx === -1) anchorIdx = index;
                                var lo = Math.min(anchorIdx, index);
                                var hi = Math.max(anchorIdx, index);
                                var sel = [];
                                for (var k = lo; k <= hi; k++) {
                                    if (!root.photoList[k].is_dir) sel.push(root.photoList[k].path);
                                }
                                root.selectedPaths = sel;
                            } else {
                                root.selectedPaths = [modelData.path];
                                // activePhotoPath stays bound to MainWindow; loadPhoto updates it
                                root.selectPhoto(modelData.path, modelData.is_remote || false);
                            }
                        }
                    }
                }
            }
        }
    }
}
}
