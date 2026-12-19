import QtQuick
import QtQuick.Layouts

// Scrim overlays hosting Export, Cloud Accounts, About, and AI Cloud Confirmation modals.
Item {
    id: modals
    anchors.fill: parent
    z: 100

    property var host: null
    property var filmstrip: null

    readonly property alias exportDialog: exportDialog
    readonly property alias cloudDialog: cloudDialog
    readonly property bool showCloudAiConfirm: !!(modals.host && modals.host.aiAssist && modals.host.aiAssist.cloudConfirmVisible)
    readonly property string cloudAiAgentLabel: (modals.host && modals.host.aiAssist)
        ? modals.host.aiAssist.agentLabel(modals.host.aiAssist.pendingConfirmAgent || modals.host.aiAssist.omarchyAgent)
        : ""

    // EXPORT MODAL OVERLAY
    Rectangle {
        visible: modals.host ? modals.host.showExportModal : false
        anchors.fill: parent
        color: Theme.scrim
        z: 100

        MouseArea {
            anchors.fill: parent
            onClicked: if (modals.host && !exportDialog.isExporting) modals.host.showExportModal = false
        }

        ExportDialog {
            id: exportDialog
            anchors.centerIn: parent
            host: modals.host
            iccProfiles: modals.host ? modals.host.iccProfiles : []
            watermarkEnabled: modals.host ? modals.host.watermarkEnabled : false
            watermarkOptions: modals.host ? modals.host.buildWatermarkOptions() : ({})
            cloudAccounts: modals.host ? modals.host.cloudAccounts : []
            uploadFolder: modals.host ? modals.host.cloudUploadFolder : "OmaStudio"
            uploadAccount: modals.host ? modals.host.cloudUploadAccount : ""
            onUploadAccountPicked: function(account) { if (modals.host) modals.host.cloudUploadAccount = account }
            onCloseRequested: if (modals.host) modals.host.showExportModal = false
            onDoExport: function(opts) { if (modals.host) modals.host.startExport(opts) }
        }
    }

    // CLOUD ACCOUNTS MODAL OVERLAY
    Rectangle {
        visible: modals.host ? modals.host.showCloudModal : false
        anchors.fill: parent
        color: Theme.scrim
        z: 100

        MouseArea {
            anchors.fill: parent
            onClicked: if (modals.host) modals.host.showCloudModal = false
        }

        CloudDialog {
            id: cloudDialog
            anchors.centerIn: parent
            visible: modals.host ? modals.host.showCloudModal : false
            providers: modals.host ? modals.host.cloudProviders : []
            accounts: modals.host ? modals.host.cloudAccounts : []
            uploadFolder: modals.host ? modals.host.cloudUploadFolder : "OmaStudio"
            onCloseRequested: if (modals.host) modals.host.showCloudModal = false
            onConnectRequested: function(provider, clientId, clientSecret) {
                if (modals.host) modals.host.connectCloudAccount(provider, clientId, clientSecret);
            }
            onCancelRequested: if (modals.host) modals.host.cancelCloudConnect()
            onBrowseRequested: function(account) {
                if (!modals.host) return;
                modals.host.showCloudModal = false;
                if (modals.filmstrip) modals.filmstrip.isCatalogMode = false;
                modals.host.openCloudFolder(account, "");
            }
            onDisconnectRequested: function(account) {
                if (modals.host) modals.host.disconnectCloudAccount(account);
            }
        }
    }

    // ABOUT / INFO MODAL OVERLAY
    Rectangle {
        visible: modals.host ? modals.host.showAboutModal : false
        anchors.fill: parent
        color: Theme.scrim
        z: 101

        MouseArea {
            anchors.fill: parent
            onClicked: if (modals.host) modals.host.showAboutModal = false
        }

        AboutDialog {
            id: aboutDialog
            anchors.centerIn: parent
            onCloseRequested: if (modals.host) modals.host.showAboutModal = false
        }
    }

    // AI LOCAL-TO-CLOUD CONFIRMATION OVERLAY
    Rectangle {
        visible: modals.showCloudAiConfirm
        anchors.fill: parent
        color: Theme.scrim
        z: 102

        MouseArea {
            anchors.fill: parent
            onClicked: if (modals.host && modals.host.aiAssist) modals.host.aiAssist.cancelCloudEdit()
        }

        Rectangle {
            id: cloudAiConfirmCard
            anchors.centerIn: parent
            width: Math.min(Theme.px(420), parent.width - Theme.px(32))
            implicitHeight: cloudAiConfirmBody.implicitHeight + Theme.px(36)
            radius: Theme.radiusLg
            color: Theme.bgSurface
            border.color: Theme.dialogBorder
            border.width: 1

            focus: visible
            onVisibleChanged: if (visible) cloudAiConfirmCard.forceActiveFocus()
            Keys.onEscapePressed: if (modals.host && modals.host.aiAssist) modals.host.aiAssist.cancelCloudEdit()

            MouseArea {
                anchors.fill: parent
                z: -1
            }

            ColumnLayout {
                id: cloudAiConfirmBody
                anchors.fill: parent
                anchors.margins: Theme.px(18)
                spacing: Theme.px(12)

                Text {
                    Layout.fillWidth: true
                    text: qsTr("Send photo to cloud AI?")
                    textFormat: Text.PlainText
                    wrapMode: Text.WordWrap
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.px(13)
                    font.weight: Font.Bold
                    color: Theme.textMain
                }

                Text {
                    Layout.fillWidth: true
                    text: qsTr("Omarchy's default AI changed to %1. Continuing will send the developed photo and your prompt to this cloud agent.").arg(modals.cloudAiAgentLabel)
                    textFormat: Text.PlainText
                    wrapMode: Text.WordWrap
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.px(10)
                    color: Theme.textMuted
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: Theme.px(8)
                    Item { Layout.fillWidth: true }
                    OmaButton {
                        text: qsTr("Cancel")
                        onClicked: if (modals.host && modals.host.aiAssist) modals.host.aiAssist.cancelCloudEdit()
                    }
                    OmaButton {
                        primary: true
                        text: qsTr("Send to %1").arg(modals.cloudAiAgentLabel)
                        onClicked: if (modals.host && modals.host.aiAssist) modals.host.aiAssist.confirmCloudEdit()
                    }
                }
            }
        }
    }
}
