import QtQuick
import QtQuick.Layouts
import QtQuick.Controls
import OmaStudio.Host

// Edit assistant: a vision model (Claude, OpenAI, OpenRouter, Gemini, Omarchy's default
// agent, Omarchy Local, Ollama or LM Studio) looks at the developed photo and sets the global
// adjustments from a request in plain words. Provider setup stores API keys in the Secret Service through the engine.
ColumnLayout {
    id: root
    // Inside a panel section, which shows the title
    property bool embedded: false
    spacing: 8
    Layout.fillWidth: true

    property string enginePath: ""
    property string activePhotoPath: ""
    // Returns the current recipe object
    property var recipeProvider: null

    property var providers: []
    property var choice: ({})
    property bool showSetup: false
    property string setupProvider: ""
    property string explanation: ""
    property bool busy: editProc.running
    property bool connecting: setupProc.running && setupProc.action === "local"

    // Normalizes an absolute directory without ".." traversal and without trailing slash
    // (preserving "/"); returns "" for empty, undefined (preview mock), relative, or unsafe values.
    function normalizeBase(base) {
        var s = String(base || "").trim();
        if (s === "" || s.charAt(0) !== "/" || /(^|\/)\.\.(\/|$)/.test(s)) return "";
        while (s.length > 1 && s.charAt(s.length - 1) === "/")
            s = s.slice(0, -1);
        return s;
    }

    function joinPath(base, rel) {
        var b = root.normalizeBase(base);
        if (b === "") return "";
        return (b === "/" ? "" : b) + rel;
    }

    // XDG bases from Host (already normalized in app/src/host.rs); optional $HOME fallbacks
    // stay "" when identical to XDG (default Omarchy layout) so zero duplicate watches exist,
    // and activate only when custom $XDG_*_HOME differs from $HOME (matching upstream
    // omarchy-local-ai / omarchy-default-agent writing directly under $HOME).
    readonly property string xdgConfigBase: root.normalizeBase(Host.xdgConfigDir)
    readonly property string xdgStateBase: root.normalizeBase(Host.xdgStateDir)
    readonly property string homeBase: root.normalizeBase(Host.homeDir)
    readonly property string fallbackConfigBase: {
        var h = root.joinPath(root.homeBase, "/.config");
        return (root.xdgConfigBase !== "" && h !== "" && h !== root.xdgConfigBase) ? h : "";
    }
    readonly property string fallbackStateBase: {
        var h = root.joinPath(root.homeBase, "/.local/state");
        return (root.xdgStateBase !== "" && h !== "" && h !== root.xdgStateBase) ? h : "";
    }

    // Omarchy's default agent (omarchy-default-agent), read live: edits through the
    // "omarchy" provider always go to whichever agent is set there
    property string omarchyAgent: ""
    property bool agentSeen: false
    property bool xdgAgentReady: false
    property bool xdgAgentPresent: false
    property string xdgAgentName: ""
    property bool homeAgentReady: false
    property string homeAgentName: ""
    property bool pendingLocalAgentFollow: false
    property bool choiceLoaded: false
    // Set when a followed Omarchy default transitions from local to a cloud agent
    property string cloudConfirmAgent: ""
    property string confirmedCloudAgent: ""
    property string pendingTransitionCloudAgent: ""
    property bool cloudConfirmVisible: false
    property string pendingEditPrompt: ""
    property string pendingEditSource: ""
    property string pendingConfirmAgent: ""
    readonly property bool omarchyLocalReady: {
        var i = 0;
        var p;
        for (i = 0; i < root.providers.length; i++) {
            p = root.providers[i];
            if (p.id === "omarchy-local") return !!p.ready;
        }
        return false;
    }
    readonly property bool omarchyAgentUsable: root.omarchyAgent === "claude"
        || root.omarchyAgent === "codex"
        || (root.omarchyAgent === "local" && root.omarchyLocalReady)
    // The saved choice is a local server (Omarchy AI, Omarchy Local, Ollama, LM Studio) that answers
    readonly property bool localConnected: {
        var i = 0;
        var p;
        for (i = 0; i < root.providers.length; i++) {
            p = root.providers[i];
            if (p.id === root.choice.provider) return p.local && p.ready;
        }
        return false;
    }
    property alias promptText: promptInput.text

    signal recipeSuggested(var recipe, string explanation)
    signal notify(string text, bool isError)
    signal editFailed(string error)
    // A local AI answered the connect request
    signal localConnectedNow()
    // User confirmed sending a chat message after a local-to-cloud default switch
    signal chatEditConfirmed(string prompt)

    Component.onCompleted: root.refresh()

    Timer {
        id: refreshTimer
        interval: 100
        repeat: false
        onTriggered: root.refresh()
    }

    function scheduleRefresh() {
        if (root.enginePath === "") return;
        refreshTimer.restart();
    }

    function refresh() {
        if (root.enginePath === "") return;
        refreshTimer.stop();
        if (listProc.running) {
            listProc.pendingRefresh = true;
            return;
        }
        listProc.pendingRefresh = false;
        listProc.command = [root.enginePath, "ai", "providers"];
        listProc.running = true;
    }

    function providerName(id) {
        for (var i = 0; i < root.providers.length; i++)
            if (root.providers[i].id === id) return root.providers[i].name;
        return id;
    }

    function isCloudAgent(name) {
        return name === "claude" || name === "codex";
    }

    function hasExplicitProvider() {
        var prov = (root.choice && root.choice.provider) ? String(root.choice.provider).trim() : "";
        return prov !== "" && prov !== "omarchy";
    }

    function isFollowingOmarchy() {
        return !root.hasExplicitProvider();
    }

    function needsCloudConfirmation() {
        if (!root.isFollowingOmarchy()) return false;
        if (!root.isCloudAgent(root.omarchyAgent)) return false;
        if (root.confirmedCloudAgent === root.omarchyAgent) return false;
        if (root.cloudConfirmAgent === root.omarchyAgent) return true;
        var prov = (root.choice && root.choice.provider) ? String(root.choice.provider).trim() : "";
        var savedModel = (root.choice && root.choice.model) ? String(root.choice.model).trim() : "";
        return prov === "omarchy" && savedModel !== "" && savedModel !== root.omarchyAgent;
    }

    function autoProviderId() {
        for (var i = 0; i < root.providers.length; i++) {
            if (root.providers[i].local && root.providers[i].ready) return root.providers[i].id;
        }
        for (var j = 0; j < root.providers.length; j++) {
            if (!root.providers[j].local && root.providers[j].ready) return root.providers[j].id;
        }
        return "";
    }

    function currentEditTarget() {
        var prov = (root.choice && root.choice.provider) ? String(root.choice.provider).trim() : root.autoProviderId();
        if (prov === "omarchy") {
            return { "provider": "omarchy", "model": String(root.omarchyAgent || "").trim() };
        }
        return { "provider": prov, "model": "" };
    }

    readonly property string statusText: {
        if (root.choice.provider === "omarchy")
            return root.providerName("omarchy") + (root.omarchyAgent ? " · " + root.agentLabel(root.omarchyAgent) : "");
        if (root.choice.provider)
            return root.providerName(root.choice.provider) + (root.choice.model ? " · " + root.choice.model : "");
        var autoName = "";
        for (var i = 0; i < root.providers.length; i++) {
            if (root.providers[i].local && root.providers[i].ready) {
                autoName = root.providers[i].id === "omarchy" && root.omarchyAgent
                    ? root.providers[i].name + " · " + root.agentLabel(root.omarchyAgent)
                    : root.providers[i].name;
                break;
            }
        }
        if (autoName === "") {
            for (var j = 0; j < root.providers.length; j++) {
                if (!root.providers[j].local && root.providers[j].ready) { autoName = root.providers[j].name; break; }
            }
        }
        if (autoName !== "") return qsTr("%1 (automatic)").arg(autoName);
        return qsTr("No provider set up");
    }

    function startEdit(boundProvider, boundAgent) {
        if (root.activePhotoPath === "" || editProc.running) return;
        var recipe = root.recipeProvider ? root.recipeProvider() : {};
        editProc.targetPhotoPath = root.activePhotoPath;
        editProc.recipeJson = JSON.stringify(recipe);
        var cmd = [root.enginePath, "ai", "edit"];
        var prov = String(boundProvider || "").trim();
        var agent = String(boundAgent || "").trim();
        if (prov !== "") cmd.push("--provider", prov);
        if (agent !== "") cmd.push("--model", agent);
        cmd.push("--prompt", promptInput.text, "--recipe", "-", "--", root.activePhotoPath);
        editProc.command = cmd;
        root.explanation = "";
        editProc.running = true;
    }

    function runEdit() {
        if (root.activePhotoPath === "" || editProc.running) return;
        if (root.needsCloudConfirmation()) {
            root.pendingEditPrompt = promptInput.text;
            root.pendingEditSource = "panel";
            root.pendingConfirmAgent = root.omarchyAgent;
            root.cloudConfirmVisible = true;
            return;
        }
        var target = root.currentEditTarget();
        root.startEdit(target.provider, target.model);
    }

    function requestChatEdit(prompt) {
        if (root.activePhotoPath === "" || editProc.running) return;
        if (root.needsCloudConfirmation()) {
            root.pendingEditPrompt = prompt;
            root.pendingEditSource = "chat";
            root.pendingConfirmAgent = root.omarchyAgent;
            root.cloudConfirmVisible = true;
            return;
        }
        root.chatEditConfirmed(prompt);
        promptInput.text = prompt;
        var target = root.currentEditTarget();
        root.startEdit(target.provider, target.model);
    }

    function cancelCloudEdit() {
        root.cloudConfirmVisible = false;
        root.pendingEditPrompt = "";
        root.pendingEditSource = "";
        root.pendingConfirmAgent = "";
    }

    function confirmCloudEdit() {
        var agent = root.pendingConfirmAgent;
        var prompt = root.pendingEditPrompt;
        var source = root.pendingEditSource;
        if (!root.isCloudAgent(agent) || agent !== root.omarchyAgent) {
            if (root.needsCloudConfirmation()) {
                root.pendingConfirmAgent = root.omarchyAgent;
                return;
            }
            root.cancelCloudEdit();
            return;
        }
        root.cloudConfirmVisible = false;
        root.pendingEditPrompt = "";
        root.pendingEditSource = "";
        root.pendingConfirmAgent = "";
        root.confirmedCloudAgent = agent;
        root.cloudConfirmAgent = "";
        var prov = (root.choice && root.choice.provider) ? String(root.choice.provider).trim() : "";
        if (prov === "omarchy") {
            if (setupProc.running) {
                root.confirmedCloudAgent = "";
                root.cloudConfirmAgent = agent;
                root.notify(qsTr("Working…"), false);
                return;
            }
            setupProc.action = "confirm-cloud";
            setupProc.silent = false;
            setupProc.pendingPrompt = prompt;
            setupProc.pendingSource = source;
            setupProc.pendingAgent = agent;
            setupProc.command = [root.enginePath, "ai", "use", "--", "omarchy", agent];
            setupProc.running = true;
            return;
        }
        if (source === "chat") root.chatEditConfirmed(prompt);
        promptInput.text = prompt;
        root.startEdit("omarchy", agent);
    }

    function parse(output) {
        try {
            return JSON.parse(String(output || ""));
        } catch (e) {
            return { "success": false, "error": qsTr("The engine gave no answer") };
        }
    }

    Process {
        id: listProc
        property bool pendingRefresh: false
        onFinished: function(exitCode, output) {
            var resp = root.parse(output);
            if (resp.success) {
                root.providers = resp.data.providers || [];
                root.choice = resp.data.choice || {};
                root.choiceLoaded = true;
                if (root.hasExplicitProvider()) {
                    root.cloudConfirmAgent = "";
                    root.pendingTransitionCloudAgent = "";
                    if (root.cloudConfirmVisible) root.cancelCloudEdit();
                } else {
                    var savedModel = String(root.choice.model || "").trim();
                    if (root.pendingTransitionCloudAgent !== "" && root.pendingTransitionCloudAgent === root.omarchyAgent) {
                        root.cloudConfirmAgent = root.pendingTransitionCloudAgent;
                        root.pendingTransitionCloudAgent = "";
                    } else if (root.choice.provider === "omarchy"
                               && savedModel !== ""
                               && savedModel !== root.omarchyAgent
                               && root.isCloudAgent(root.omarchyAgent)
                               && root.confirmedCloudAgent !== root.omarchyAgent) {
                        root.cloudConfirmAgent = root.omarchyAgent;
                    }
                }
            }
            if (listProc.pendingRefresh) {
                listProc.pendingRefresh = false;
                root.refresh();
                return;
            }
            if (root.pendingLocalAgentFollow) {
                root.pendingLocalAgentFollow = false;
                if (resp.success && root.omarchyAgent === "local")
                    root.followOrNotifyOmarchyAgent("local");
                return;
            }
            if (resp.success
                && root.choice.provider === "omarchy"
                && !String(root.choice.model || "").trim()
                && root.omarchyAgent === "local"
                && root.omarchyLocalReady) {
                root.syncLocalOmarchyBaseline(false);
            }
        }
    }

    Process {
        id: editProc
        stdinEnabled: true
        property string recipeJson: ""
        property string targetPhotoPath: ""
        onStarted: {
            var payload = editProc.recipeJson + "\n";
            editProc.recipeJson = "";
            if (!editProc.write(payload)) {
                editProc.running = false;
                var err = qsTr("AI edit failed");
                root.notify(err, true);
                root.editFailed(err);
            }
        }
        onFinished: function(exitCode, output) {
            if (editProc.targetPhotoPath !== "" && editProc.targetPhotoPath !== root.activePhotoPath) {
                return;
            }
            var resp = root.parse(output);
            if (resp.success) {
                root.explanation = resp.data.explanation || "";
                root.recipeSuggested(resp.data.recipe, root.explanation);
            } else {
                var err = String(resp.error || qsTr("AI edit failed")).split("\n")[0];
                if (err.indexOf("changed from ") !== -1) {
                    root.confirmedCloudAgent = "";
                    root.refresh();
                }
                root.notify(err, true);
                root.editFailed(err);
            }
        }
    }

    Process {
        id: setupProc
        property string action: ""
        property bool silent: false
        property string pendingPrompt: ""
        property string pendingSource: ""
        property string pendingAgent: ""
        stdinEnabled: true
        onStarted: {
            // The key travels on stdin, never as an argument
            if (setupProc.action === "key") {
                var key = keyInput.text + "\n";
                keyInput.text = "";
                if (!setupProc.write(key)) {
                    setupProc.running = false;
                    root.notify(qsTr("Failed"), true);
                }
            }
        }
        onFinished: function(exitCode, output) {
            var resp = root.parse(output);
            var act = setupProc.action;
            var isSilent = setupProc.silent;
            var pPrompt = setupProc.pendingPrompt;
            var pSource = setupProc.pendingSource;
            var pAgent = setupProc.pendingAgent;
            setupProc.silent = false;
            setupProc.pendingPrompt = "";
            setupProc.pendingSource = "";
            setupProc.pendingAgent = "";

            if (act === "confirm-cloud") {
                if (resp.success) {
                    root.choice = resp.data || root.choice;
                    if (pAgent !== root.omarchyAgent) {
                        root.confirmedCloudAgent = "";
                        if (root.isCloudAgent(root.omarchyAgent)) {
                            root.cloudConfirmAgent = root.omarchyAgent;
                            root.pendingEditPrompt = pPrompt;
                            root.pendingEditSource = pSource;
                            root.pendingConfirmAgent = root.omarchyAgent;
                            root.cloudConfirmVisible = true;
                        }
                        root.refresh();
                        return;
                    }
                    if (pSource === "chat") root.chatEditConfirmed(pPrompt);
                    promptInput.text = pPrompt;
                    root.startEdit("omarchy", pAgent);
                } else {
                    root.confirmedCloudAgent = "";
                    if (pAgent !== "") root.cloudConfirmAgent = pAgent;
                    root.notify(String(resp.error || qsTr("Failed")).split("\n")[0], true);
                }
                root.refresh();
                return;
            }

            if (act === "sync-local") {
                if (resp.success) {
                    root.choice = resp.data || root.choice;
                    if (!isSilent)
                        root.notify(qsTr("Omarchy's default AI is now %1").arg(root.agentLabel("local")), false);
                } else if (!isSilent) {
                    root.notify(String(resp.error || qsTr("Failed")).split("\n")[0], true);
                }
                root.refresh();
                return;
            }

            if (resp.success && (act === "use" || act === "local")) {
                root.cloudConfirmAgent = "";
                root.pendingTransitionCloudAgent = "";
                if (root.cloudConfirmVisible) root.cancelCloudEdit();
                if (resp.data && resp.data.provider === "omarchy" && root.isCloudAgent(resp.data.model))
                    root.confirmedCloudAgent = resp.data.model;
                else
                    root.confirmedCloudAgent = "";
            }

            var localModel = resp.success
                ? (resp.data.provider === "omarchy" ? root.agentLabel(resp.data.model) : resp.data.model)
                : "";
            var ok = act === "key" ? qsTr("API key stored in the keyring")
                   : act === "local" ? qsTr("Connected to local AI: %1").arg(localModel)
                   : qsTr("Provider saved");
            root.notify(resp.success ? ok : String(resp.error || qsTr("Failed")).split("\n")[0], !resp.success);
            if (resp.success && act === "local") root.localConnectedNow();
            root.refresh();
        }
    }

    // Digests keep only fields that affect provider readiness/ordering, preventing
    // status.json download progress ticks or network.json heartbeats from thrashing
    // `omastudio-engine ai providers` (secret-tool + localhost probes).
    function statusDigest(raw) {
        var d, models, keys, parts, i, m;
        try {
            d = JSON.parse(String(raw || ""));
            if (!d || typeof d !== "object") return "";
            models = d.models && typeof d.models === "object" ? d.models : {};
            keys = Object.keys(models).sort();
            parts = [String(d.last || "")];
            for (i = 0; i < keys.length; i++) {
                m = models[keys[i]];
                if (!m || typeof m !== "object") continue;
                parts.push(keys[i] + "|" + String(m.recipe || "") + "|" + String(m.kind || "")
                    + "|" + String(m.unit || "") + "|" + String(m.sub_state || "")
                    + "|" + String(m.endpoint || ""));
            }
            return parts.join("\n");
        } catch (e) {
            return String(raw || "");
        }
    }

    function networkDigest(raw) {
        var d, models, keys, parts, i, m;
        try {
            d = JSON.parse(String(raw || ""));
            if (!d || typeof d !== "object") return "";
            models = d.models && typeof d.models === "object" ? d.models : {};
            keys = Object.keys(models).sort();
            parts = [];
            for (i = 0; i < keys.length; i++) {
                m = models[keys[i]];
                if (!m || typeof m !== "object") continue;
                parts.push(keys[i] + "|" + String(m.host || "") + "|" + String(m.recipe || "")
                    + "|" + String(m.kind || "") + "|" + String(m.paired === true)
                    + "|" + String(m.offline || "") + "|" + String(m.unit || "")
                    + "|" + String(m.endpoint || ""));
            }
            return parts.join("\n");
        } catch (e) {
            return String(raw || "");
        }
    }

    function handleLocalWatchUpdate(watcher, digest) {
        var first = !watcher.seen;
        watcher.seen = true;
        if (first) {
            watcher.lastDigest = digest;
            return;
        }
        if (digest === watcher.lastDigest) return;
        watcher.lastDigest = digest;
        root.scheduleRefresh();
    }

    function syncOmarchyAgent() {
        var name;
        if (agentFile.path !== "" && !root.xdgAgentReady) return;
        if (agentFallbackFile.path !== "" && !root.homeAgentReady) return;
        name = root.xdgAgentPresent ? root.xdgAgentName : root.homeAgentName;
        root.agentChanged(name);
    }

    WatchedFile {
        id: agentFile
        path: root.joinPath(root.xdgConfigBase, "/omarchy/defaults/agent")
        watch: true
        onLoaded: {
            root.xdgAgentPresent = true;
            root.xdgAgentName = String(agentFile.text).split("\n")[0].trim();
            root.xdgAgentReady = true;
            root.syncOmarchyAgent();
        }
        onLoadFailed: {
            root.xdgAgentPresent = false;
            root.xdgAgentName = "";
            root.xdgAgentReady = true;
            root.syncOmarchyAgent();
        }
    }

    WatchedFile {
        id: agentFallbackFile
        path: root.joinPath(root.fallbackConfigBase, "/omarchy/defaults/agent")
        watch: true
        onLoaded: {
            root.homeAgentName = String(agentFallbackFile.text).split("\n")[0].trim();
            root.homeAgentReady = true;
            root.syncOmarchyAgent();
        }
        onLoadFailed: {
            root.homeAgentName = "";
            root.homeAgentReady = true;
            root.syncOmarchyAgent();
        }
    }

    WatchedFile {
        id: localModelFile
        property bool seen: false
        property string lastDigest: ""
        path: root.joinPath(root.xdgConfigBase, "/omarchy/defaults/local-model")
        watch: true
        onLoaded: root.handleLocalWatchUpdate(localModelFile, String(localModelFile.text).split("\n")[0].trim())
        onLoadFailed: root.handleLocalWatchUpdate(localModelFile, "")
    }

    WatchedFile {
        id: localModelFallbackFile
        property bool seen: false
        property string lastDigest: ""
        path: root.joinPath(root.fallbackConfigBase, "/omarchy/defaults/local-model")
        watch: true
        onLoaded: root.handleLocalWatchUpdate(localModelFallbackFile, String(localModelFallbackFile.text).split("\n")[0].trim())
        onLoadFailed: root.handleLocalWatchUpdate(localModelFallbackFile, "")
    }

    WatchedFile {
        id: localStatusFile
        property bool seen: false
        property string lastDigest: ""
        path: root.joinPath(root.xdgStateBase, "/omarchy/agent-local/status.json")
        watch: true
        onLoaded: root.handleLocalWatchUpdate(localStatusFile, root.statusDigest(localStatusFile.text))
        onLoadFailed: root.handleLocalWatchUpdate(localStatusFile, "")
    }

    WatchedFile {
        id: localStatusFallbackFile
        property bool seen: false
        property string lastDigest: ""
        path: root.joinPath(root.fallbackStateBase, "/omarchy/agent-local/status.json")
        watch: true
        onLoaded: root.handleLocalWatchUpdate(localStatusFallbackFile, root.statusDigest(localStatusFallbackFile.text))
        onLoadFailed: root.handleLocalWatchUpdate(localStatusFallbackFile, "")
    }

    WatchedFile {
        id: localNetworkFile
        property bool seen: false
        property string lastDigest: ""
        path: root.joinPath(root.xdgStateBase, "/omarchy/agent-local/network.json")
        watch: true
        onLoaded: root.handleLocalWatchUpdate(localNetworkFile, root.networkDigest(localNetworkFile.text))
        onLoadFailed: root.handleLocalWatchUpdate(localNetworkFile, "")
    }

    WatchedFile {
        id: localNetworkFallbackFile
        property bool seen: false
        property string lastDigest: ""
        path: root.joinPath(root.fallbackStateBase, "/omarchy/agent-local/network.json")
        watch: true
        onLoaded: root.handleLocalWatchUpdate(localNetworkFallbackFile, root.networkDigest(localNetworkFallbackFile.text))
        onLoadFailed: root.handleLocalWatchUpdate(localNetworkFallbackFile, "")
    }

    function syncLocalOmarchyBaseline(notifyUser) {
        if (root.enginePath === "" || root.choice.provider !== "omarchy") return;
        if (!root.omarchyLocalReady || root.omarchyAgent !== "local") return;
        var savedModel = root.choice.model ? String(root.choice.model).trim() : "";
        if (savedModel === "local" || setupProc.running) {
            if (notifyUser)
                root.notify(qsTr("Omarchy's default AI is now %1").arg(root.agentLabel("local")), false);
            return;
        }
        setupProc.action = "sync-local";
        setupProc.silent = !notifyUser;
        setupProc.command = [root.enginePath, "ai", "use", "--", "omarchy", "local"];
        setupProc.running = true;
    }

    function followOrNotifyOmarchyAgent(name) {
        // Never overwrite an explicitly selected provider (e.g. omarchy-local, ollama, lmstudio, or cloud API).
        if (root.hasExplicitProvider()) return;
        if (root.choice.provider === "omarchy") {
            if (name === "local" && root.omarchyLocalReady) {
                root.syncLocalOmarchyBaseline(true);
                return;
            }
            root.notify(root.omarchyAgentUsable ? qsTr("Omarchy's default AI is now %1").arg(root.agentLabel(name))
                                                : qsTr("Omarchy's default AI %1 cannot edit photos; choose claude or codex").arg(name || "-"),
                        !root.omarchyAgentUsable);
        } else if (root.omarchyAgentUsable && root.isCloudAgent(name)) {
            root.notify(qsTr("Omarchy's default AI is now %1").arg(root.agentLabel(name)), false);
        }
    }

    // When the user picks another default agent in Omarchy, preserve any explicit
    // provider choice. When following Omarchy's default ("omarchy" or automatic),
    // require confirmation before sending a photo if the agent changed from local to cloud.
    function agentChanged(name) {
        var first = !root.agentSeen;
        var prev = root.omarchyAgent;
        root.agentSeen = true;
        if (!first && name === prev) return;
        root.omarchyAgent = name;
        root.pendingLocalAgentFollow = false;

        if (!first) {
            if (root.isCloudAgent(name)) {
                root.confirmedCloudAgent = "";
                if (!root.choiceLoaded) {
                    root.pendingTransitionCloudAgent = name;
                } else if (root.isFollowingOmarchy()) {
                    root.cloudConfirmAgent = name;
                    if (root.cloudConfirmVisible) root.pendingConfirmAgent = name;
                }
            } else {
                root.cloudConfirmAgent = "";
                root.confirmedCloudAgent = "";
                root.pendingTransitionCloudAgent = "";
                if (root.cloudConfirmVisible) root.cancelCloudEdit();
            }
        } else if (root.choiceLoaded) {
            var savedModel = String(root.choice.model || "").trim();
            if (root.choice.provider === "omarchy"
                && savedModel !== ""
                && savedModel !== name
                && root.isCloudAgent(name)
                && root.confirmedCloudAgent !== name) {
                root.cloudConfirmAgent = name;
            } else if (root.choice.provider === "omarchy"
                       && savedModel === ""
                       && name === "local"
                       && root.omarchyLocalReady) {
                root.syncLocalOmarchyBaseline(false);
            }
        }

        if (first) {
            if (root.providers.length === 0 && !listProc.running) root.refresh();
            return;
        }
        if (root.enginePath === "") return;
        if (name === "local") {
            // Re-probe omarchy-local readiness before notifying or updating the local baseline
            root.pendingLocalAgentFollow = true;
            root.refresh();
            return;
        }
        root.refresh();
        if (root.choiceLoaded)
            root.followOrNotifyOmarchyAgent(name);
    }

    function agentLabel(name) {
        if (name === "claude") return "Claude";
        if (name === "codex") return "Codex";
        if (name === "local") return "Omarchy Local";
        return name;
    }

    function storeKey() {
        if (root.setupProvider === "" || keyInput.text.length === 0 || setupProc.running) return;
        setupProc.action = "key";
        setupProc.command = [root.enginePath, "ai", "key", "--", root.setupProvider];
        setupProc.running = true;
    }

    // Connects to the AI set up on this machine: Omarchy's default agent, Omarchy Local, Ollama, LM Studio
    function connectLocal() {
        if (root.enginePath === "" || setupProc.running) return;
        setupProc.action = "local";
        setupProc.command = [root.enginePath, "ai", "local"];
        setupProc.running = true;
    }

    function useProvider() {
        if (root.setupProvider === "" || setupProc.running) return;
        setupProc.action = "use";
        var cmd = [root.enginePath, "ai", "use", "--", root.setupProvider];
        if (modelInput.text.trim().length > 0) cmd.push(modelInput.text.trim());
        setupProc.command = cmd;
        setupProc.running = true;
    }

    component SmallButton: Rectangle {
        id: sb
        property string label: ""
        property bool primary: false
        signal clicked()
        implicitWidth: sbText.implicitWidth + 16
        implicitHeight: Theme.sp(24)
        radius: Theme.r(4)
        opacity: enabled ? 1.0 : 0.4
        color: primary ? (sbMouse.containsMouse ? Theme.accentHover : Theme.accent) : (sbMouse.containsMouse ? Theme.bgCardHover : Theme.bgCard)
        border.color: primary ? "transparent" : Theme.controlBorder("normal")
        border.width: 1
        Text {
            id: sbText
            anchors.centerIn: parent
            text: sb.label
            textFormat: Text.PlainText
            font.family: Theme.fontFamily
            font.pixelSize: Theme.px(9)
            font.weight: Font.Bold
            color: sb.primary ? Theme.onColor(sbMouse.containsMouse ? Theme.accentHover : Theme.accent) : Theme.textMain
        }
        MouseArea {
            id: sbMouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: sb.clicked()
        }
    }

    component InputBox: Rectangle {
        property bool focused: false
        Layout.fillWidth: true
        implicitHeight: Theme.sp(28)
        radius: Theme.r(4)
        color: Theme.bgCard
        border.color: focused ? Theme.accent : Theme.controlBorder("normal")
        border.width: 1
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: 4
        Text {
            visible: !root.embedded
            font.family: Theme.fontFamily
            text: qsTr("Assistant")
            textFormat: Text.PlainText
            font.pixelSize: Theme.px(10)
            font.weight: Font.DemiBold
            font.letterSpacing: 1
            color: Theme.textDim
            Layout.fillWidth: true
        }
        Item { Layout.fillWidth: true; visible: root.embedded }
        SmallButton {
            label: root.showSetup ? qsTr("Done") : qsTr("Set up")
            onClicked: {
                root.showSetup = !root.showSetup;
                if (root.showSetup) root.refresh();
            }
        }
    }

    Text {
        font.family: Theme.fontFamily
        Layout.fillWidth: true
        text: root.statusText
        elide: Text.ElideRight
        textFormat: Text.PlainText
        font.pixelSize: Theme.px(9)
        color: Theme.textMuted
    }

    InputBox {
        focused: promptInput.activeFocus
        BoundedTextInput {
            id: promptInput
            anchors.fill: parent
            anchors.margins: 6
            verticalAlignment: TextEdit.AlignVCenter
            maxLength: 400
            font.family: Theme.fontFamily
            font.pixelSize: Theme.px(10)
            color: Theme.textMain
            placeholderText: qsTr("e.g. warmer, moody evening light, recover the sky")
            placeholderTextColor: Theme.textDim
            onAccepted: root.runEdit()
        }
    }

    SmallButton {
        Layout.fillWidth: true
        primary: true
        label: root.busy ? qsTr("Working…") : qsTr("Edit")
        enabled: !root.busy && root.activePhotoPath !== ""
        onClicked: root.runEdit()
    }

    Text {
        font.family: Theme.fontFamily
        visible: root.explanation !== ""
        Layout.fillWidth: true
        wrapMode: Text.WordWrap
        text: root.explanation
        textFormat: Text.PlainText
        font.pixelSize: Theme.px(10)
        color: Theme.textMain
    }

    // Provider setup
    ColumnLayout {
        visible: root.showSetup
        Layout.fillWidth: true
        spacing: 6

        Flow {
            Layout.fillWidth: true
            spacing: 4
            Repeater {
                model: root.providers
                delegate: Rectangle {
                    property bool isCur: root.setupProvider === modelData.id
                    implicitWidth: pText.implicitWidth + 14
                    implicitHeight: Theme.sp(22)
                    radius: Theme.r(4)
                    color: isCur ? Theme.controlFill("selected") : Theme.controlFill("normal")
                    border.color: modelData.ready ? Theme.accentGreen : Theme.border
                    border.width: 1
                    Text {
                        font.family: Theme.fontFamily
                        id: pText
                        anchors.centerIn: parent
                        text: modelData.name
                        textFormat: Text.PlainText
                        font.pixelSize: Theme.px(9)
                        font.weight: parent.isCur ? Font.Bold : Font.Normal
                        color: parent.isCur ? Theme.selectedText : Theme.textMain
                    }
                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            root.setupProvider = modelData.id;
                            modelInput.text = root.choice.provider === modelData.id ? (root.choice.model || "") : modelData.default_model;
                        }
                    }
                }
            }
        }

        Text {
            font.family: Theme.fontFamily
            visible: root.setupProvider !== ""
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            textFormat: Text.PlainText
            font.pixelSize: Theme.px(9)
            color: Theme.textMuted
            text: {
                for (var i = 0; i < root.providers.length; i++) {
                    var p = root.providers[i];
                    if (p.id !== root.setupProvider) continue;
                    if (p.local) return p.ready ? qsTr("Running. Models: %1").arg((p.models || []).join(", ")) : qsTr("Not running. Start it to use local models.");
                    return p.ready ? qsTr("API key stored.") : qsTr("No API key stored yet.");
                }
                return "";
            }
        }

        InputBox {
            visible: root.setupProvider !== ""
            focused: modelInput.activeFocus
            BoundedTextInput {
                id: modelInput
                anchors.fill: parent
                anchors.margins: 6
                verticalAlignment: TextEdit.AlignVCenter
                maxLength: 120
                font.family: Theme.fontFamily
                font.pixelSize: Theme.px(10)
                color: Theme.textMain
                placeholderText: qsTr("Model (empty: provider default or first local model)")
                placeholderTextColor: Theme.textDim
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 6
            visible: {
                for (var i = 0; i < root.providers.length; i++)
                    if (root.providers[i].id === root.setupProvider) return !root.providers[i].local;
                return false;
            }
            InputBox {
                focused: keyInput.activeFocus
                TextInput {
                    id: keyInput
                    anchors.fill: parent
                    anchors.margins: 6
                    verticalAlignment: TextInput.AlignVCenter
                    echoMode: TextInput.Password
                    maximumLength: 512
                    selectByMouse: true
                    selectionColor: Theme.withAlpha(Theme.accent, Theme.selectionAlpha)
                    selectedTextColor: Theme.textMain
                    clip: true
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.px(10)
                    color: Theme.textMain
                    onAccepted: root.storeKey()
                    Text {
                        font.family: Theme.fontFamily
                        visible: keyInput.text.length === 0
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("API key")
                        textFormat: Text.PlainText
                        font.pixelSize: Theme.px(10)
                        color: Theme.textDim
                    }
                }
            }
            SmallButton {
                label: qsTr("Store key")
                enabled: keyInput.text.length > 0 && !setupProc.running
                onClicked: root.storeKey()
            }
        }

        SmallButton {
            visible: root.setupProvider !== ""
            Layout.fillWidth: true
            label: qsTr("Use %1").arg(root.providerName(root.setupProvider))
            enabled: !setupProc.running
            onClicked: root.useProvider()
        }
    }
}
