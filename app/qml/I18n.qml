pragma Singleton
import QtQuick
import OmaStudio.Host

// Interface language. Translations live in app/i18n/qml_<code>.ts; the picker lists
// those compiled into the binary, each under its own name.
QtObject {
    id: root

    // Native names; tools/i18n/check.py fails when a translation has no entry here
    readonly property var nativeNames: ({
        "ar": "العربية",
        "bg": "Български",
        "bn": "বাংলা",
        "ca": "Català",
        "cs": "Čeština",
        "da": "Dansk",
        "de": "Deutsch",
        "el": "Ελληνικά",
        "en": "English",
        "es": "Español",
        "et": "Eesti",
        "fa": "فارسی",
        "fi": "Suomi",
        "fil": "Filipino",
        "fr": "Français",
        "ga": "Gaeilge",
        "he": "עברית",
        "hi": "हिन्दी",
        "hr": "Hrvatski",
        "hu": "Magyar",
        "id": "Bahasa Indonesia",
        "is": "Íslenska",
        "it": "Italiano",
        "ja": "日本語",
        "ko": "한국어",
        "lt": "Lietuvių",
        "lv": "Latviešu",
        "ms": "Bahasa Melayu",
        "nb": "Norsk bokmål",
        "nl": "Nederlands",
        "pl": "Polski",
        "pt": "Português (Portugal)",
        "pt_BR": "Português (Brasil)",
        "ro": "Română",
        "ru": "Русский",
        "si": "සිංහල",
        "sk": "Slovenčina",
        "sl": "Slovenščina",
        "sr": "Српски",
        "sv": "Svenska",
        "sw": "Kiswahili",
        "ta": "தமிழ்",
        "th": "ไทย",
        "tr": "Türkçe",
        "uk": "Українська",
        "ur": "اردو",
        "uz": "Oʻzbekcha",
        "vi": "Tiếng Việt",
        "zh_CN": "简体中文",
        "zh_TW": "繁體中文"
    })

    readonly property var codes: Host.availableLanguages.split(",").filter(function(c) { return c.length > 0; })

    // [{ code, name }] sorted by name, "System default" first
    readonly property var languages: {
        var list = root.codes.map(function(c) { return { "code": c, "name": root.nativeNames[c] || c }; });
        list.sort(function(a, b) { return a.name.localeCompare(b.name); });
        var sys = root.nativeNames[Host.systemLanguage] || Host.systemLanguage;
        return [{ "code": "", "name": qsTr("System default (%1)").arg(sys) }].concat(list);
    }

    // Qt 6.7+ CLDR likelySubtags resolves bare "pt" to Brazil ("pt_BR"), which
    // would load qml_pt_BR.qm and format Brazil dates; bridge "pt" to "pt_PT" at
    // the Qt boundary so European Portuguese loads qml_pt_PT.qm and pt_PT formats.
    function qtLocaleCode(code) {
        var c = String(code || "");
        if (c === "pt") c = "pt_PT";
        return c;
    }

    readonly property string current: Qt.uiLanguage === "pt_PT" ? "pt" : Qt.uiLanguage
    readonly property string choice: Host.languageChoice
    // Arabic, Hebrew, Persian and Urdu lay the interface out right to left; the
    // base-tag check backs up Qt.locale() for Urdu and regional tags.
    readonly property bool rightToLeft: Qt.locale(root.qtLocaleCode(root.current)).textDirection === Qt.RightToLeft
        || /^(ar|fa|he|ur)(?:$|[-_.@])/i.test(String(root.current || ""))
    // Regional format locale (Setup > Region > Formats via 51-omarchy-region),
    // falling back to the active interface language when no override is set.
    readonly property string formatLocale: (Host.formatLocale || "") !== "" ? Host.formatLocale : root.current

    function parseIsoDate(iso) {
        var raw, m, y, mo, day, hh, mi, ss, frac, ms, tz, tzParts, sign, oh, om, offsetMin, d;
        if (iso === undefined || iso === null) return null;
        raw = String(iso).trim();
        if (raw === "") return null;
        m = raw.match(/^(\d{4})-(\d{2})-(\d{2})(?:T(\d{2}):(\d{2})(?::(\d{2})(?:\.(\d+))?)?(Z|[+-]\d{2}:?\d{2})?)?$/);
        if (!m) return null;
        y = Number(m[1]);
        mo = Number(m[2]);
        day = Number(m[3]);
        if (mo < 1 || mo > 12 || day < 1 || day > 31) return null;
        if (m[4] === undefined) {
            d = new Date(0);
            d.setFullYear(y, mo - 1, day);
            d.setHours(0, 0, 0, 0);
            if (isNaN(d.getTime()) || d.getFullYear() !== y || d.getMonth() !== mo - 1 || d.getDate() !== day) {
                return null;
            }
            return d;
        }
        hh = Number(m[4]);
        mi = Number(m[5]);
        ss = m[6] !== undefined ? Number(m[6]) : 0;
        if (hh > 23 || mi > 59 || ss > 59) return null;
        ms = 0;
        if (m[7] !== undefined) {
            frac = (m[7] + "000").slice(0, 3);
            ms = Number(frac);
        }
        tz = m[8];
        if (tz !== undefined) {
            offsetMin = 0;
            sign = 1;
            if (tz !== "Z") {
                sign = tz.charAt(0) === "-" ? -1 : 1;
                tzParts = tz.slice(1).replace(":", "");
                oh = Number(tzParts.slice(0, 2));
                om = Number(tzParts.slice(2, 4));
                if (oh > 23 || om > 59) return null;
                offsetMin = oh * 60 + om;
            }
            d = new Date(0);
            d.setUTCFullYear(y, mo - 1, day);
            d.setUTCHours(hh, mi, ss, ms);
            if (isNaN(d.getTime())
                    || d.getUTCFullYear() !== y
                    || d.getUTCMonth() !== mo - 1
                    || d.getUTCDate() !== day
                    || d.getUTCHours() !== hh
                    || d.getUTCMinutes() !== mi
                    || d.getUTCSeconds() !== ss) {
                return null;
            }
            if (offsetMin !== 0) {
                d = new Date(d.getTime() - sign * offsetMin * 60000);
            }
            return isNaN(d.getTime()) ? null : d;
        }
        d = new Date(0);
        d.setFullYear(y, mo - 1, day);
        d.setHours(hh, mi, ss, ms);
        if (isNaN(d.getTime()) || d.getFullYear() !== y || d.getMonth() !== mo - 1 || d.getDate() !== day) {
            return null;
        }
        return d;
    }

    function resolveLocale() {
        var fmtCode, uiCode, loc, fallbackName;
        // Read both reactive sources unconditionally so QML bindings re-evaluate
        // whenever either Host.formatLocale or Qt.uiLanguage changes.
        fmtCode = root.qtLocaleCode(root.formatLocale);
        uiCode = root.qtLocaleCode(root.current);
        if (fmtCode !== "") {
            loc = Qt.locale(fmtCode);
            if (loc && loc.name !== "C") return loc;
        }
        if (uiCode !== "") {
            loc = Qt.locale(uiCode);
            if (loc && loc.name !== "C") return loc;
        }
        fallbackName = "en_US";
        return Qt.locale(fallbackName);
    }

    function formatDateTime(iso) {
        var d = root.parseIsoDate(iso);
        if (!d) return "";
        return d.toLocaleString(root.resolveLocale(), Locale.ShortFormat);
    }

    function formatDate(iso) {
        var d = root.parseIsoDate(iso);
        if (!d) return "";
        return d.toLocaleDateString(root.resolveLocale(), Locale.ShortFormat);
    }

    function apply() {
        var target = root.qtLocaleCode(Host.uiLanguage);
        if (Qt.uiLanguage !== target) Qt.uiLanguage = target;
    }

    // The singleton is created while the window is still being built, so the
    // translation is in place before any component reports its first message
    Component.onCompleted: root.apply()

    // Omarchy's language (Setup > Language) switches the desktop at once; following
    // the system, the interface switches with it
    property WatchedFile omarchyLanguage: WatchedFile {
        path: Host.omarchyLanguageFile
        watch: path !== ""
        onLoaded: { Host.refreshSystemLanguage(); root.apply(); }
        onLoadFailed: { Host.refreshSystemLanguage(); root.apply(); }
    }

    // Omarchy's region formats (Setup > Region > Formats, 51-omarchy-region);
    // deleting the file (`omarchy region formats default`) triggers onLoadFailed.
    property WatchedFile omarchyRegion: WatchedFile {
        path: Host.omarchyRegionFile || ""
        watch: path !== ""
        onLoaded: Host.refreshFormatLocale()
        onLoadFailed: Host.refreshFormatLocale()
    }

    // "" follows the system language again
    function setLanguage(code) {
        var saved = Host.setUiLanguage(code);
        root.apply();
        return saved;
    }

    // Scene names the engine reports in English
    function sceneType(name) {
        switch (String(name || "")) {
        case "Standard": return qsTr("Standard");
        case "Portrait": return qsTr("Portrait");
        case "Landscape / Nature": return qsTr("Landscape / Nature");
        case "Night / Low-Light": return qsTr("Night / Low-Light");
        case "Street & Architecture": return qsTr("Street & Architecture");
        case "Golden Hour / Sunset": return qsTr("Golden Hour / Sunset");
        }
        return String(name || "");
    }

    function sceneDescription(name, fallback) {
        switch (String(name || "")) {
        case "Standard": return qsTr("General balanced scene");
        case "Portrait": return qsTr("Skin tones detected. Suggested: soft contrast, warm tones and gentle clarity.");
        case "Landscape / Nature": return qsTr("Greenery or sky detected. Suggested: vivid landscape colours.");
        case "Night / Low-Light": return qsTr("Low-light scene with deep shadows. Suggested: noise reduction and moody tones.");
        case "Street & Architecture": return qsTr("Urban or architectural scene. Suggested: a muted documentary look.");
        case "Golden Hour / Sunset": return qsTr("Warm golden light detected. Suggested: warm glow and soft contrast.");
        }
        return String(fallback || "");
    }
}
