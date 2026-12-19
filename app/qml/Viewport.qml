import QtQuick
import QtQuick.Layouts
import QtQuick.Window
import QtQuick.Controls
import OmaStudio.Host

Rectangle {
    id: root

    // Neutral surround so the theme's tint does not shift how colours are judged:
    // "dark" (default), "grey" (middle grey) or "theme"
    property string surround: "dark"
    signal surroundCycled(string next)
    readonly property color surroundColor: surround === "grey" ? "#5a5a5a"
        : surround === "theme" ? Theme.bgDark : "#1c1c1c"
    color: surroundColor
    clip: true

    readonly property bool rhiAvailable: rhiViewport.available
    signal dmaBufFailed()

    property string imageSource: ""
    property int revisionCounter: 0
    function toImageUrl(src, rev) {
        if (!src || src.length === 0) return "";
        if (src.indexOf("image://") === 0 || src.indexOf("file://") === 0 || src.indexOf("qrc:/") === 0)
            return src;
        var url = Host.localFileUrl(src);
        return url !== "" ? (url + "?v=" + rev) : "";
    }
    function showDmaBufPreview(url, generation, w, h, colorSpace) {
        rhiViewport.presentFrame(generation, w, h, colorSpace);
        root.imageSource = url;
    }
    function clearDmaBuf() {
        rhiViewport.clearFrame();
    }
    onImageSourceChanged: {
        if (!root.imageSource || root.imageSource.length === 0) {
            rhiViewport.clearFrame();
            imgBuffer0.source = "";
            imgBuffer1.source = "";
            mainImage.currentSource = "";
            return;
        }
        // A new preview means new adjustments: the detail view and the loupe follow
        if (root.detailWanted) detailTimer.restart();
        if (root.loupeActive) root.sendLoupeRequest();
        if (root.imageSource.indexOf("dmabuf://") === 0) {
            return;
        }
        rhiViewport.clearFrame();
        root.revisionCounter++;
        var nextSrc = root.toImageUrl(root.imageSource, root.revisionCounter);

        if (imgBuffer0.status !== Image.Ready && imgBuffer1.status !== Image.Ready) {
            imgBuffer0.source = nextSrc;
        } else if (mainImage.activeBuffer === 0) {
            imgBuffer1.source = nextSrc;
        } else {
            imgBuffer0.source = nextSrc;
        }
    }

    property real zoomFactor: 1.0

    // Pixel-exact detail view. The preview is a reduced development; once the photo
    // is shown larger than the preview's own pixels, the engine renders the visible
    // part from the full-resolution frame at the screen's physical pixel size, and it
    // is drawn unscaled over the preview (1 rendered pixel = 1 screen pixel).
    property int fullWidth: 0
    property int fullHeight: 0
    readonly property real dpr: Screen.devicePixelRatio > 0 ? Screen.devicePixelRatio : 1.0
    // Screen pixels per full-resolution pixel (1.0 = 100%)
    readonly property real pixelScale: (root.fullWidth > 0 && root.fitWidth > 0) ? root.fitWidth * root.zoomFactor * root.dpr / root.fullWidth : root.zoomFactor
    readonly property bool detailWanted: root.fullWidth > 0 && root.imageSource !== ""
        && Math.abs(root.rotationAngle) < 0.01 && !root.flipH && !root.flipV
        && !root.isCropMode && !root.isSplitView
        && !root.showHighlightMask && !root.showShadowMask
        && root.fitWidth * root.zoomFactor * root.dpr > mainImage.imageWidth * 1.05
    property var detailRegion: null          // normalised x, y, w, h of the shown detail
    property var detailRequest: null         // what the next request asks for
    property bool detailPending: false
    readonly property bool detailShown: detailImage.visible
    readonly property real previewWidth: mainImage.imageWidth
    readonly property real previewHeight: mainImage.imageHeight
    readonly property alias previewSourceItem: previewSurface
    signal detailRequested(var region, int outWidth, int outHeight)

    // Loupe: the full-resolution photo at 1:1 around the pointer, whatever the zoom
    property bool loupeActive: false
    property point loupeCursor: Qt.point(-1, -1)   // in the viewport
    property var loupeUv: null                      // photo point under the pointer, normalised
    property var loupeRequest: null
    property var loupeShown: null                   // { region, path } of the last render
    property bool loupePending: false
    readonly property real loupeSize: Theme.px(220)
    signal loupeRequested(var region, int outWidth, int outHeight)

    // Focus peaking and the compare view are owned by the window, which renders them
    property bool focusPeaking: false
    signal focusPeakingToggled()
    property bool compareActive: false
    property string compareImage: ""
    property var compareChoices: []                  // [{ id, label }]
    property string compareChoice: ""
    signal compareToggled()
    signal compareChoicePicked(string id)

    function loupeRegionAt(u, v) {
        if (root.fullWidth <= 0 || root.fullHeight <= 0) return null;
        var px = Math.round(root.loupeSize * root.dpr);
        var w = Math.min(1, px / root.fullWidth), h = Math.min(1, px / root.fullHeight);
        var x = Math.max(0, Math.min(1 - w, u - w / 2)), y = Math.max(0, Math.min(1 - h, v - h / 2));
        return { "region": [x, y, w, h], "outWidth": Math.round(w * root.fullWidth), "outHeight": Math.round(h * root.fullHeight) };
    }

    function sendLoupeRequest() {
        var r = root.loupeRequest;
        if (!r || root.loupePending || !root.loupeActive) return;
        root.loupePending = true;
        root.loupeRequested(r.region, r.outWidth, r.outHeight);
    }

    function updateLoupe(x, y) {
        root.loupeCursor = Qt.point(x, y);
        var p = canvasArea.mapToItem(mainImage, x, y);
        var u = p.x / Math.max(1, mainImage.width), v = p.y / Math.max(1, mainImage.height);
        if (u < 0 || u > 1 || v < 0 || v > 1) {
            root.loupeUv = null;
            return;
        }
        root.loupeUv = [u, v];
        root.loupeRequest = root.loupeRegionAt(u, v);
        root.sendLoupeRequest();
    }

    // Answer from the engine; asks again if the pointer has moved a pixel or more since
    function showLoupe(path, region) {
        root.loupePending = false;
        root.loupeShown = { "region": region, "path": root.toImageUrl(path, ++root.revisionCounter) };
        var want = root.loupeRequest;
        if (want && (Math.abs(want.region[0] - region[0]) * root.fullWidth >= 1
                     || Math.abs(want.region[1] - region[1]) * root.fullHeight >= 1))
            root.sendLoupeRequest();
    }

    onLoupeActiveChanged: {
        root.loupeShown = null;
        root.loupePending = false;
    }

    // zoomFactor at which one full-resolution pixel covers `scale` screen pixels
    function zoomForPixelScale(scale) {
        if (root.fullWidth <= 0 || root.fitWidth <= 0) return scale;
        return scale * root.fullWidth / (root.fitWidth * root.dpr);
    }

    // The visible part of the photo, snapped to physical pixels
    function visibleDetail() {
        var effW = root.fitWidth * root.zoomFactor;
        var effH = root.fitHeight * root.zoomFactor;
        if (effW <= 0 || effH <= 0) return null;
        var left = root.width / 2 + root.panX - effW / 2;
        var top = root.height / 2 + root.panY - effH / 2;
        var d = root.dpr;
        var x0 = Math.ceil(Math.max(0, left) * d) / d;
        var y0 = Math.ceil(Math.max(0, top) * d) / d;
        var x1 = Math.floor(Math.min(root.width, left + effW) * d) / d;
        var y1 = Math.floor(Math.min(root.height, top + effH) * d) / d;
        if (x1 - x0 < 2 || y1 - y0 < 2) return null;
        return {
            screen: [x0, y0, x1 - x0, y1 - y0],
            region: [(x0 - left) / effW, (y0 - top) / effH, (x1 - x0) / effW, (y1 - y0) / effH],
            outWidth: Math.round((x1 - x0) * d),
            outHeight: Math.round((y1 - y0) * d)
        };
    }

    function scheduleDetail() {
        detailImage.visible = false;
        root.detailRegion = null;
        if (root.detailWanted) detailTimer.restart(); else detailTimer.stop();
    }

    function sendDetailRequest() {
        var v = root.visibleDetail();
        if (!v || !root.detailWanted) return;
        root.detailRequest = v;
        if (root.detailPending) return;   // sent again when the running one answers
        root.detailPending = true;
        root.detailRequested(v.region, v.outWidth, v.outHeight);
    }

    // Answer from the engine; shown only if the view hasn't moved since
    function showDetail(path, region) {
        root.detailPending = false;
        var want = root.detailRequest;
        if (!want || !root.detailWanted) return;
        var same = Math.abs(want.region[0] - region[0]) < 1e-3 && Math.abs(want.region[1] - region[1]) < 1e-3
            && Math.abs(want.region[2] - region[2]) < 1e-3 && Math.abs(want.region[3] - region[3]) < 1e-3;
        if (!same) {
            root.sendDetailRequest();
            return;
        }
        root.detailRegion = want;
        detailImage.source = root.toImageUrl(path, ++root.revisionCounter);
    }

    function detailFailed() {
        root.detailPending = false;
        root.loupePending = false;
    }

    onZoomFactorChanged: scheduleDetail()
    onPanXChanged: scheduleDetail()
    onPanYChanged: scheduleDetail()
    onRotationAngleChanged: scheduleDetail()
    onDetailWantedChanged: scheduleDetail()
    onDprChanged: scheduleDetail()
    onFullWidthChanged: scheduleDetail()

    Timer {
        id: detailTimer
        interval: 140
        onTriggered: root.sendDetailRequest()
    }
    property real rotationAngle: 0.0
    property bool flipH: false
    property bool flipV: false
    property real panX: 0.0
    property real panY: 0.0

    property bool isSplitView: false
    property real splitRatio: 0.5
    property bool showHighlightMask: false
    property bool showShadowMask: false

    // Navigator sync properties (normalized 0.0 to 1.0)
    property real normX: 0.5
    property real normY: 0.5
    property real normW: 1.0
    property real normH: 1.0

    // Crop and Composition Guides State
    property bool isCropMode: false
    property real cropX: 0.0
    property real cropY: 0.0
    property real cropW: 1.0
    property real cropH: 1.0
    property string cropAspect: "Original"
    property int guideMode: 1 // 1: Rule of Thirds, 2: Golden Ratio, 3: Golden Spiral, 0: Off

    // Live Watermark Preview Properties
    property bool watermarkEnabled: false
    property string watermarkType: "text"
    property string watermarkText: "OmaStudio Photography"
    property string watermarkLogoPath: ""
    property int watermarkPositionIndex: 8
    property real watermarkOpacity: 0.85
    property int watermarkSize: 14
    property int watermarkMargin: 24
    property string watermarkColorHex: "#ffffff"
    property bool watermarkDropShadow: true
    property var exifMetadata: null

    // Mask editing on the photo (see MaskOverlay)
    property string maskTool: ""
    property var maskShape: null
    property real maskBrushSize: 0.05
    property real maskBrushFeather: 0.5
    property bool maskBrushErase: false
    signal maskShapeEdited(var shape)
    signal maskStrokePainted(var points, real aspect)
    signal maskColourPicked(real r, real g, real b)

    // Perspective correction of the recipe. The engine renders the corrected photo;
    // the mask and spot overlays work in the uncorrected photo's coordinates, so they
    // are drawn through the same homography to stay on the parts they belong to.
    property real perspectiveVertical: 0.0
    property real perspectiveHorizontal: 0.0
    property real perspectiveScale: 100.0

    // Mirrors detail::perspective_matrix in the engine: row-major 3x3 in centred
    // pixel coordinates, or null for no correction
    function perspectiveMatrix(w, h) {
        var s = Math.max(50, Math.min(150, perspectiveScale)) / 100;
        if (w <= 0 || h <= 0 || (Math.abs(perspectiveVertical) < 0.05 && Math.abs(perspectiveHorizontal) < 0.05 && Math.abs(s - 1) < 1e-4))
            return null;
        var ax = Math.max(-100, Math.min(100, perspectiveVertical)) / 100 * 30 * Math.PI / 180;
        var ay = Math.max(-100, Math.min(100, perspectiveHorizontal)) / 100 * 30 * Math.PI / 180;
        var f = 2.0 * Math.sqrt(w * w + h * h) / 2;
        var sx = Math.sin(ax), cx = Math.cos(ax), sy = Math.sin(ay), cy = Math.cos(ay);
        return [s * cy, s * sy * sx, 0, 0, s * cx, 0, -sy / f, cy * sx / f, 1];
    }

    // The homography in item coordinates as a 4x4 transform (identity without one)
    function overlayTransform(w, h) {
        var m = perspectiveMatrix(w, h);
        if (!m) return Qt.matrix4x4();
        var ox = w / 2, oy = h / 2;
        // T(o) * H * T(-o)
        var a = m[0], b = m[1], c = m[3], d = m[4], g = m[6], k = m[7];
        var wz = 1 - g * ox - k * oy;
        return Qt.matrix4x4(
            a + ox * g, b + ox * k, 0, -(a * ox + b * oy) + ox * wz,
            c + oy * g, d + oy * k, 0, -(c * ox + d * oy) + oy * wz,
            0, 0, 1, 0,
            g, k, 0, wz);
    }

    // Heal and clone spots (see RetouchOverlay)
    property bool retouchActive: false
    property var retouchSpots: []
    property int retouchSelected: -1
    property string retouchMode: "heal"
    property real retouchRadius: 0.02
    property real retouchFeather: 0.3
    property real retouchOpacity: 1.0
    signal retouchSpotsEdited(var spots)
    signal retouchSpotSelected(int index)

    signal splitRatioChangedByUser(real ratio)
    signal rotationChangedByUser(real angle)
    signal cropChangedByUser(real cx, real cy, real cw, real ch, string aspect)
    signal fileDropped(string filePath)
    signal folderDropped(string folderPath)

    function resetCrop() {
        root.cropX = 0.0;
        root.cropY = 0.0;
        root.cropW = 1.0;
        root.cropH = 1.0;
        root.cropAspect = "Original";
        root.cropChangedByUser(0.0, 0.0, 1.0, 1.0, "Original");
    }

    function lockedCropNormAspect() {
        if (root.cropAspect === "Free") return 0.0;
        var baseAspect = (mainImage.imageWidth > 0 && mainImage.imageHeight > 0)
            ? (mainImage.imageWidth / mainImage.imageHeight) : 1.0;
        var quarterTurn = (Math.round(Math.abs(root.rotationAngle) / 90.0) % 2) === 1;
        var targetRatio = baseAspect;
        if (root.cropAspect === "1:1") targetRatio = 1.0;
        else if (root.cropAspect === "4:5") targetRatio = 4.0 / 5.0;
        else if (root.cropAspect === "16:9") targetRatio = 16.0 / 9.0;
        else if (root.cropAspect === "9:16") targetRatio = 9.0 / 16.0;
        else if (root.cropAspect === "3:2") targetRatio = 3.0 / 2.0;
        if (quarterTurn && root.cropAspect !== "Original" && targetRatio > 0.0) {
            targetRatio = 1.0 / targetRatio;
        }
        return baseAspect > 0 ? (targetRatio / baseAspect) : 1.0;
    }

    // Computes a clamped [0, 1] crop rectangle from a captured start snapshot and
    // normalized pointer delta (dx, dy) in mainImage space, honoring locked cropAspect.
    function applyCropHandleDrag(handle, startRect, dx, dy) {
        var minSize = 0.05;
        var sx = startRect.x, sy = startRect.y, sw = startRect.w, sh = startRect.h;
        var left = sx, top = sy, right = sx + sw, bottom = sy + sh;

        if (handle === "move") {
            var nx = Math.max(0.0, Math.min(1.0 - sw, sx + dx));
            var ny = Math.max(0.0, Math.min(1.0 - sh, sy + dy));
            root.cropX = nx;
            root.cropY = ny;
            root.cropChangedByUser(root.cropX, root.cropY, root.cropW, root.cropH, root.cropAspect);
            return;
        }

        var normAspect = root.lockedCropNormAspect();
        var hasLeft = handle === "tl" || handle === "bl" || handle === "l";
        var hasRight = handle === "tr" || handle === "br" || handle === "r";
        var hasTop = handle === "tl" || handle === "tr" || handle === "t";
        var hasBottom = handle === "bl" || handle === "br" || handle === "b";

        if (normAspect <= 0.0) {
            if (hasLeft) left = Math.max(0.0, Math.min(right - minSize, sx + dx));
            if (hasRight) right = Math.min(1.0, Math.max(left + minSize, sx + sw + dx));
            if (hasTop) top = Math.max(0.0, Math.min(bottom - minSize, sy + dy));
            if (hasBottom) bottom = Math.min(1.0, Math.max(top + minSize, sy + sh + dy));
            root.cropX = left;
            root.cropY = top;
            root.cropW = right - left;
            root.cropH = bottom - top;
            root.cropChangedByUser(root.cropX, root.cropY, root.cropW, root.cropH, root.cropAspect);
            return;
        }

        var minW = Math.max(minSize, minSize * normAspect);
        var minH = Math.max(minSize, minSize / normAspect);
        var newW, newH, maxW, maxH;

        if ((hasLeft || hasRight) && (hasTop || hasBottom)) {
            // Corner drag: opposite corner is anchored
            var anchorX = hasLeft ? right : left;
            var anchorY = hasTop ? bottom : top;
            var rawW = hasLeft ? (anchorX - (sx + dx)) : ((sx + sw + dx) - anchorX);
            var rawH = hasTop ? (anchorY - (sy + dy)) : ((sy + sh + dy) - anchorY);
            maxW = hasLeft ? anchorX : (1.0 - anchorX);
            maxH = hasTop ? anchorY : (1.0 - anchorY);
            var capW = Math.min(maxW, maxH * normAspect);
            if (Math.abs(rawW - sw) >= Math.abs(rawH - sh) * normAspect) {
                newW = Math.max(minW, Math.min(capW, rawW));
                newH = newW / normAspect;
            } else {
                newH = Math.max(minH, Math.min(capW / normAspect, rawH));
                newW = newH * normAspect;
            }
            left = hasLeft ? (anchorX - newW) : anchorX;
            top = hasTop ? (anchorY - newH) : anchorY;
        } else if (hasLeft || hasRight) {
            // Horizontal edge drag with aspect lock: opposite edge anchored, vertical centered
            var ax = hasLeft ? right : left;
            var cy = sy + sh * 0.5;
            maxW = hasLeft ? ax : (1.0 - ax);
            maxH = Math.min(1.0, 2.0 * Math.min(cy, 1.0 - cy));
            var capEW = Math.min(maxW, maxH * normAspect);
            var propW = hasLeft ? (ax - (sx + dx)) : ((sx + sw + dx) - ax);
            newW = Math.max(minW, Math.min(capEW, propW));
            newH = newW / normAspect;
            left = hasLeft ? (ax - newW) : ax;
            top = Math.max(0.0, Math.min(1.0 - newH, cy - newH * 0.5));
        } else {
            // Vertical edge drag with aspect lock: opposite edge anchored, horizontal centered
            var ay = hasTop ? bottom : top;
            var cx = sx + sw * 0.5;
            maxH = hasTop ? ay : (1.0 - ay);
            maxW = Math.min(1.0, 2.0 * Math.min(cx, 1.0 - cx));
            var capEH = Math.min(maxH, maxW / normAspect);
            var propH = hasTop ? (ay - (sy + dy)) : ((sy + sh + dy) - ay);
            newH = Math.max(minH, Math.min(capEH, propH));
            newW = newH * normAspect;
            top = hasTop ? (ay - newH) : ay;
            left = Math.max(0.0, Math.min(1.0 - newW, cx - newW * 0.5));
        }

        root.cropX = Math.max(0.0, Math.min(1.0 - newW, left));
        root.cropY = Math.max(0.0, Math.min(1.0 - newH, top));
        root.cropW = Math.max(minSize, Math.min(1.0 - root.cropX, newW));
        root.cropH = Math.max(minSize, Math.min(1.0 - root.cropY, newH));
        root.cropChangedByUser(root.cropX, root.cropY, root.cropW, root.cropH, root.cropAspect);
    }

    function applyAspectPreset(aspect) {
        root.cropAspect = aspect;
        var baseAspect = (mainImage.imageWidth > 0 && mainImage.imageHeight > 0)
            ? (mainImage.imageWidth / mainImage.imageHeight) : 1.0;
        var quarterTurn = (Math.round(Math.abs(root.rotationAngle) / 90.0) % 2) === 1;

        var targetRatio = baseAspect;
        if (aspect === "1:1") targetRatio = 1.0;
        else if (aspect === "4:5") targetRatio = 4.0 / 5.0;
        else if (aspect === "16:9") targetRatio = 16.0 / 9.0;
        else if (aspect === "9:16") targetRatio = 9.0 / 16.0;
        else if (aspect === "3:2") targetRatio = 3.0 / 2.0;
        else if (aspect === "Free") {
            root.cropChangedByUser(root.cropX, root.cropY, root.cropW, root.cropH, "Free");
            return;
        }
        if (quarterTurn && aspect !== "Original" && targetRatio > 0.0) {
            targetRatio = 1.0 / targetRatio;
        }

        var newW = 1.0;
        var newH = 1.0;
        if (targetRatio > baseAspect) {
            newW = 1.0;
            newH = (baseAspect / targetRatio);
        } else {
            newH = 1.0;
            newW = (targetRatio / baseAspect);
        }
        root.cropW = Math.max(0.1, Math.min(1.0, newW));
        root.cropH = Math.max(0.1, Math.min(1.0, newH));
        root.cropX = (1.0 - root.cropW) / 2.0;
        root.cropY = (1.0 - root.cropH) / 2.0;
        root.cropChangedByUser(root.cropX, root.cropY, root.cropW, root.cropH, aspect);
    }

    // Rotated bounding-box scale factors so rotated photos fit cleanly without clipping
    readonly property real rotRad: Math.abs(root.rotationAngle) * Math.PI / 180.0
    readonly property real rotCos: Math.abs(Math.cos(rotRad))
    readonly property real rotSin: Math.abs(Math.sin(rotRad))
    readonly property real fitScale: {
        if (mainImage.imageWidth <= 0 || mainImage.imageHeight <= 0 || width <= 0 || height <= 0) return 1.0;
        var bw = mainImage.imageWidth * rotCos + mainImage.imageHeight * rotSin;
        var bh = mainImage.imageWidth * rotSin + mainImage.imageHeight * rotCos;
        return Math.min(width / Math.max(1.0, bw), height / Math.max(1.0, bh));
    }

    // Base fitted size of image inside viewport (accounting for rotation bounding box)
    readonly property real fitWidth: (mainImage.imageWidth > 0 && mainImage.imageHeight > 0 && width > 0 && height > 0)
        ? mainImage.imageWidth * fitScale : width

    readonly property real fitHeight: (mainImage.imageWidth > 0 && mainImage.imageHeight > 0 && width > 0 && height > 0)
        ? mainImage.imageHeight * fitScale : height

    // Up to 8x the fit size, or 4:1 on the photo's own pixels for large files
    readonly property real maxZoom: Math.max(8.0, root.zoomForPixelScale(4.0))

    function updateNormCoordinates() {
        var effW = fitWidth * root.zoomFactor;
        var effH = fitHeight * root.zoomFactor;
        if (effW <= 0 || effH <= 0) return;

        root.normW = Math.max(0.1, Math.min(1.0, root.width / effW));
        root.normH = Math.max(0.1, Math.min(1.0, root.height / effH));

        var nx = 0.5 - (root.panX / effW);
        var ny = 0.5 - (root.panY / effH);

        root.normX = Math.max(0.0, Math.min(1.0, nx));
        root.normY = Math.max(0.0, Math.min(1.0, ny));
    }

    function clampPan() {
        var effW = fitWidth * root.zoomFactor;
        var effH = fitHeight * root.zoomFactor;
        var boundW = effW * rotCos + effH * rotSin;
        var boundH = effW * rotSin + effH * rotCos;
        if (root.zoomFactor <= 1.02 && Math.abs(root.rotationAngle) < 0.5) {
            // Soft center when fit
            root.panX = 0;
            root.panY = 0;
            return;
        }
        // Keep photo safely bounded inside viewport so it never flies off-screen
        var maxPanX = Math.max(40, (boundW - root.width) / 2 + 100);
        var maxPanY = Math.max(40, (boundH - root.height) / 2 + 100);
        root.panX = Math.max(-maxPanX, Math.min(maxPanX, root.panX));
        root.panY = Math.max(-maxPanY, Math.min(maxPanY, root.panY));
    }

    function setNormCenter(targetX, targetY) {
        var effW = fitWidth * root.zoomFactor;
        var effH = fitHeight * root.zoomFactor;
        root.panX = (0.5 - targetX) * effW;
        root.panY = (0.5 - targetY) * effH;
        clampPan();
        updateNormCoordinates();
    }

    function setZoomAtPoint(cx, cy, targetZoom) {
        var oldZoom = root.zoomFactor;
        var newZoom = Math.max(0.2, Math.min(root.maxZoom, targetZoom));
        if (Math.abs(newZoom - oldZoom) < 0.0005) return;

        var curCenterX = root.width / 2 + root.panX;
        var curCenterY = root.height / 2 + root.panY;
        var dx = cx - curCenterX;
        var dy = cy - curCenterY;

        root.zoomFactor = newZoom;
        root.panX += dx * (1.0 - newZoom / oldZoom);
        root.panY += dy * (1.0 - newZoom / oldZoom);
        clampPan();
        updateNormCoordinates();
    }

    function zoomRelativeAt(cx, cy, factor) {
        setZoomAtPoint(cx, cy, root.zoomFactor * factor);
    }

    function resetTransform() {
        resetAnim.start();
    }

    function resetZoomFit() {
        resetZoomAnim.start();
    }

    function resetRotation() {
        resetRotAnim.start();
    }

    function rotateStep(deltaDegrees) {
        var cur = root.rotationAngle;
        var target = Math.round((cur + deltaDegrees) / 90.0) * 90.0;
        while (target > 180.0) target -= 360.0;
        while (target <= -180.0) target += 360.0;
        rotStepAnim.to = target;
        rotStepAnim.start();
    }

    function setZoomAbsolute(z) {
        absZoomAnim.to = z;
        absZoomAnim.start();
    }

    // Smooth Animations
    ParallelAnimation {
        id: resetAnim
        NumberAnimation { target: root; property: "zoomFactor"; to: 1.0; duration: Theme.duration(220); easing.type: Easing.OutCubic }
        NumberAnimation { target: root; property: "rotationAngle"; to: 0.0; duration: Theme.duration(220); easing.type: Easing.OutCubic }
        NumberAnimation { target: root; property: "panX"; to: 0.0; duration: Theme.duration(220); easing.type: Easing.OutCubic }
        NumberAnimation { target: root; property: "panY"; to: 0.0; duration: Theme.duration(220); easing.type: Easing.OutCubic }
        onFinished: {
            root.updateNormCoordinates();
            root.rotationChangedByUser(0.0);
        }
    }

    ParallelAnimation {
        id: resetZoomAnim
        NumberAnimation { target: root; property: "zoomFactor"; to: 1.0; duration: Theme.duration(220); easing.type: Easing.OutCubic }
        NumberAnimation { target: root; property: "panX"; to: 0.0; duration: Theme.duration(220); easing.type: Easing.OutCubic }
        NumberAnimation { target: root; property: "panY"; to: 0.0; duration: Theme.duration(220); easing.type: Easing.OutCubic }
        onFinished: root.updateNormCoordinates()
    }

    NumberAnimation {
        id: resetRotAnim
        target: root
        property: "rotationAngle"
        to: 0.0
        duration: Theme.duration(220)
        easing.type: Easing.OutCubic
        onFinished: {
            root.updateNormCoordinates();
            root.rotationChangedByUser(0.0);
        }
    }

    NumberAnimation {
        id: rotStepAnim
        target: root
        property: "rotationAngle"
        duration: Theme.duration(200)
        easing.type: Easing.OutCubic
        onFinished: {
            root.updateNormCoordinates();
            root.rotationChangedByUser(root.rotationAngle);
        }
    }

    ParallelAnimation {
        id: absZoomAnim
        property alias to: zoomPropAnim.to
        NumberAnimation { id: zoomPropAnim; target: root; property: "zoomFactor"; duration: Theme.duration(220); easing.type: Easing.OutCubic }
        NumberAnimation { target: root; property: "panX"; to: 0.0; duration: Theme.duration(220); easing.type: Easing.OutCubic }
        NumberAnimation { target: root; property: "panY"; to: 0.0; duration: Theme.duration(220); easing.type: Easing.OutCubic }
        onFinished: root.updateNormCoordinates()
    }

    // MAIN CANVAS AREA
    Item {
        id: canvasArea
        anchors.fill: parent
        clip: true

        // Solid opaque studio canvas backdrop (Guarantees zero compositor leak)
        Rectangle {
            anchors.fill: parent
            color: root.surroundColor
            z: -100
        }

        // TRANSFORM CONTAINER (Target of scale, rotation, flip, and pan)
        Item {
            id: transformContainer
            width: root.fitWidth
            height: root.fitHeight
            x: (parent.width - root.fitWidth) / 2 + root.panX
            y: (parent.height - root.fitHeight) / 2 + root.panY
            scale: root.zoomFactor
            rotation: root.rotationAngle
            transformOrigin: Item.Center
            transform: Scale {
                origin.x: transformContainer.width / 2
                origin.y: transformContainer.height / 2
                xScale: root.flipH ? -1.0 : 1.0
                yScale: root.flipV ? -1.0 : 1.0
            }

            // 100% Solid Underlay directly under photo bounding box
            Rectangle {
                anchors.fill: parent
                color: root.surroundColor
                z: -10
            }

            // MAIN IMAGE CANVAS (Double-Buffered Zero-Flicker Architecture)
            Item {
                id: mainImage
                anchors.fill: parent

                property int activeBuffer: 0
                property string currentSource: ""
                readonly property var currentActiveImage: activeBuffer === 0 ? imgBuffer0 : imgBuffer1
                readonly property var pendingImage: activeBuffer === 0 ? imgBuffer1 : imgBuffer0
                readonly property real imageWidth: (rhiViewport.dmaBufActive && rhiViewport.frameWidth > 0)
                    ? rhiViewport.frameWidth
                    : ((currentActiveImage && currentActiveImage.implicitWidth > 0)
                        ? currentActiveImage.implicitWidth
                        : ((pendingImage && pendingImage.implicitWidth > 0) ? pendingImage.implicitWidth : 1))
                readonly property real imageHeight: (rhiViewport.dmaBufActive && rhiViewport.frameHeight > 0)
                    ? rhiViewport.frameHeight
                    : ((currentActiveImage && currentActiveImage.implicitHeight > 0)
                        ? currentActiveImage.implicitHeight
                        : ((pendingImage && pendingImage.implicitHeight > 0) ? pendingImage.implicitHeight : 1))

                Item {
                    id: previewSurface
                    anchors.fill: parent

                    Image {
                        id: imgBuffer0
                        anchors.fill: parent
                        fillMode: Image.PreserveAspectFit
                        asynchronous: true
                        cache: false
                        smooth: true
                        mipmap: true
                        visible: opacity > 0.001
                        opacity: (!rhiViewport.dmaBufActive && mainImage.activeBuffer === 0) ? 1.0 : 0.0
                        z: mainImage.activeBuffer === 0 ? 2 : 1

                        onStatusChanged: {
                            if (status === Image.Ready) {
                                if (mainImage.activeBuffer === 1 || mainImage.currentSource === "") {
                                    mainImage.activeBuffer = 0;
                                    mainImage.currentSource = source;
                                }
                            }
                        }
                    }

                    Image {
                        id: imgBuffer1
                        anchors.fill: parent
                        fillMode: Image.PreserveAspectFit
                        asynchronous: true
                        cache: false
                        smooth: true
                        mipmap: true
                        visible: opacity > 0.001
                        opacity: (!rhiViewport.dmaBufActive && mainImage.activeBuffer === 1) ? 1.0 : 0.0
                        z: mainImage.activeBuffer === 1 ? 2 : 1

                        onStatusChanged: {
                            if (status === Image.Ready) {
                                if (mainImage.activeBuffer === 0 || mainImage.currentSource === "") {
                                    mainImage.activeBuffer = 1;
                                    mainImage.currentSource = source;
                                }
                            }
                        }
                    }

                    // Zero-copy Vulkan QQuickRhiItem viewport for DMA-BUF + SYNC_FD FP16 previews
                    OmaRhiViewport {
                        id: rhiViewport
                        anchors.fill: parent
                        zoomScale: root.zoomFactor
                        visible: available && (dmaBufActive || root.imageSource.indexOf("dmabuf://") === 0)
                        z: 3
                        onDmaBufFailed: root.dmaBufFailed()
                    }
                }

                // Live Watermark Preview Overlay
                WatermarkOverlay {
                    id: liveWatermarkOverlay
                    anchors.fill: parent
                    shown: root.watermarkEnabled
                    watermarkType: root.watermarkType
                    text: root.watermarkText
                    logoPath: root.watermarkLogoPath
                    positionIndex: root.watermarkPositionIndex
                    watermarkOpacity: root.watermarkOpacity
                    size: root.watermarkSize
                    margin: root.watermarkMargin
                    colorHex: root.watermarkColorHex
                    dropShadow: root.watermarkDropShadow
                    cropX: root.cropX
                    cropY: root.cropY
                    cropW: root.cropW
                    cropH: root.cropH
                    exifMetadata: root.exifMetadata
                    z: 5
                }

                // Interactive Split Comparison Curtain
                Rectangle {
                    id: splitLine
                    visible: root.isSplitView
                    x: mainImage.width * root.splitRatio - width / 2
                    y: 0
                    width: 3
                    height: mainImage.height
                    color: "#ffffff"
                    z: 10

                    Rectangle {
                        width: 26
                        height: 26
                        radius: 13
                        anchors.centerIn: parent
                        color: "#ffffff"
                        border.color: Theme.bgBase
                        border.width: 2

                        Text {
                            font.family: Theme.fontFamily
                            anchors.centerIn: parent
                            text: "< | >"
                            textFormat: Text.PlainText
                            font.pixelSize: Theme.px(8)
                            font.weight: Font.Bold
                            color: Theme.onColor("#ffffff")
                        }
                    }

                    MouseArea {
                        id: splitDragArea
                        anchors.fill: parent
                        anchors.margins: -12
                        cursorShape: Qt.SplitHCursor

                        onPositionChanged: function(mouse) {
                            if (pressed && mainImage.width > 0) {
                                var pt = splitDragArea.mapToItem(mainImage, mouse.x, mouse.y);
                                var newRatio = pt.x / mainImage.width;
                                root.splitRatio = Math.max(0.05, Math.min(0.95, newRatio));
                                root.splitRatioChangedByUser(root.splitRatio);
                            }
                        }
                    }
                }

                // Mask painting, colour picking and gradient handles
                MaskOverlay {
                    id: maskOverlay
                    anchors.fill: parent
                    z: 20
                    transform: Matrix4x4 { matrix: root.overlayTransform(mainImage.width, mainImage.height) }
                    tool: root.isCropMode ? "" : root.maskTool
                    shape: root.maskShape
                    brushSize: root.maskBrushSize
                    brushFeather: root.maskBrushFeather
                    brushErase: root.maskBrushErase
                    imageSource: String(mainImage.currentSource)
                    onShapeEdited: function(shape) { root.maskShapeEdited(shape) }
                    onStrokePainted: function(points) { root.maskStrokePainted(points, mainImage.height / Math.max(1, mainImage.width)) }
                    onColourPicked: function(r, g, b) { root.maskColourPicked(r, g, b) }
                }

                RetouchOverlay {
                    anchors.fill: parent
                    z: 21
                    transform: Matrix4x4 { matrix: root.overlayTransform(mainImage.width, mainImage.height) }
                    active: root.retouchActive && !root.isCropMode
                    spots: root.retouchSpots
                    selected: root.retouchSelected
                    mode: root.retouchMode
                    radius: root.retouchRadius
                    feather: root.retouchFeather
                    opacity_: root.retouchOpacity
                    onSpotsEdited: function(spots) { root.retouchSpotsEdited(spots) }
                    onSpotSelected: function(index) { root.retouchSpotSelected(index) }
                }

                // Interactive Crop Overlay & Composition Guides
                Item {
                    id: cropOverlayContainer
                    anchors.fill: parent
                    visible: root.isCropMode || root.cropW < 0.999 || root.cropH < 0.999

                    readonly property real curCropX: mainImage.width * root.cropX
                    readonly property real curCropY: mainImage.height * root.cropY
                    readonly property real curCropW: mainImage.width * root.cropW
                    readonly property real curCropH: mainImage.height * root.cropH

                    // Dimmed outer masks
                    Rectangle {
                        x: 0; y: 0; width: parent.width; height: cropOverlayContainer.curCropY
                        color: Qt.rgba(0, 0, 0, root.isCropMode ? 0.65 : 0.40)
                    }
                    Rectangle {
                        x: 0; y: cropOverlayContainer.curCropY + cropOverlayContainer.curCropH
                        width: parent.width; height: Math.max(0, parent.height - y)
                        color: Qt.rgba(0, 0, 0, root.isCropMode ? 0.65 : 0.40)
                    }
                    Rectangle {
                        x: 0; y: cropOverlayContainer.curCropY
                        width: cropOverlayContainer.curCropX; height: cropOverlayContainer.curCropH
                        color: Qt.rgba(0, 0, 0, root.isCropMode ? 0.65 : 0.40)
                    }
                    Rectangle {
                        x: cropOverlayContainer.curCropX + cropOverlayContainer.curCropW
                        y: cropOverlayContainer.curCropY
                        width: Math.max(0, parent.width - x); height: cropOverlayContainer.curCropH
                        color: Qt.rgba(0, 0, 0, root.isCropMode ? 0.65 : 0.40)
                    }

                    // The Crop Box
                    Rectangle {
                        id: cropBox
                        x: cropOverlayContainer.curCropX
                        y: cropOverlayContainer.curCropY
                        width: cropOverlayContainer.curCropW
                        height: cropOverlayContainer.curCropH
                        color: "transparent"
                        border.color: "#ffffff"
                        border.width: root.isCropMode ? 1.5 : 1.0

                        // Composition Guide Lines Canvas
                        Canvas {
                            id: guideCanvas
                            anchors.fill: parent
                            visible: root.isCropMode && root.guideMode > 0

                            onPaint: {
                                var ctx = getContext("2d");
                                ctx.clearRect(0, 0, width, height);
                                ctx.strokeStyle = "rgba(255, 255, 255, 0.45)";
                                ctx.lineWidth = 1;

                                if (root.guideMode === 1) {
                                    // Rule of Thirds (3x3 grid)
                                    ctx.beginPath();
                                    ctx.moveTo(width / 3, 0); ctx.lineTo(width / 3, height);
                                    ctx.moveTo((width * 2) / 3, 0); ctx.lineTo((width * 2) / 3, height);
                                    ctx.moveTo(0, height / 3); ctx.lineTo(width, height / 3);
                                    ctx.moveTo(0, (height * 2) / 3); ctx.lineTo(width, (height * 2) / 3);
                                    ctx.stroke();
                                } else if (root.guideMode === 2) {
                                    // Golden Ratio (Phi Grid: 0.382 and 0.618)
                                    var phi1 = 0.382 * width, phi2 = 0.618 * width;
                                    var phiY1 = 0.382 * height, phiY2 = 0.618 * height;
                                    ctx.beginPath();
                                    ctx.moveTo(phi1, 0); ctx.lineTo(phi1, height);
                                    ctx.moveTo(phi2, 0); ctx.lineTo(phi2, height);
                                    ctx.moveTo(0, phiY1); ctx.lineTo(width, phiY1);
                                    ctx.moveTo(0, phiY2); ctx.lineTo(width, phiY2);
                                    ctx.stroke();
                                } else if (root.guideMode === 3) {
                                    // Golden Spiral (7-quarter Fibonacci subdivision across golden rectangles)
                                    var invPhi = 0.6180339887;
                                    var rx = 0, ry = 0, rw = width, rh = height;
                                    ctx.beginPath();
                                    for (var step = 0; step < 7 && rw > 1 && rh > 1; step++) {
                                        var dir = step % 4;
                                        var s, cx, cy, radX, radY, a0, a1;
                                        if (dir === 0) {
                                            s = rw * invPhi;
                                            cx = rx + s; cy = ry + rh; radX = s; radY = rh;
                                            a0 = Math.PI; a1 = 1.5 * Math.PI;
                                            rx += s; rw -= s;
                                        } else if (dir === 1) {
                                            s = rh * invPhi;
                                            cx = rx; cy = ry + s; radX = rw; radY = s;
                                            a0 = 1.5 * Math.PI; a1 = 2.0 * Math.PI;
                                            ry += s; rh -= s;
                                        } else if (dir === 2) {
                                            s = rw * invPhi;
                                            cx = rx + rw - s; cy = ry; radX = s; radY = rh;
                                            a0 = 0.0; a1 = 0.5 * Math.PI;
                                            rw -= s;
                                        } else {
                                            s = rh * invPhi;
                                            cx = rx + rw; cy = ry + rh - s; radX = rw; radY = s;
                                            a0 = 0.5 * Math.PI; a1 = Math.PI;
                                            rh -= s;
                                        }
                                        var segs = 16;
                                        for (var k = 0; k <= segs; k++) {
                                            var ang = a0 + (a1 - a0) * (k / segs);
                                            var px = cx + Math.cos(ang) * radX;
                                            var py = cy + Math.sin(ang) * radY;
                                            if (step === 0 && k === 0) ctx.moveTo(px, py);
                                            else ctx.lineTo(px, py);
                                        }
                                    }
                                    ctx.stroke();
                                }
                            }

                            Connections {
                                target: root
                                function onGuideModeChanged() { guideCanvas.requestPaint(); }
                                function onCropWChanged() { guideCanvas.requestPaint(); }
                                function onCropHChanged() { guideCanvas.requestPaint(); }
                            }
                        }

                        // Drag Whole Crop Box (mainImage coordinates from captured press snapshot)
                        MouseArea {
                            id: cropBoxDrag
                            anchors.fill: parent
                            enabled: root.isCropMode
                            cursorShape: Qt.SizeAllCursor

                            property real pressImgX: 0
                            property real pressImgY: 0
                            property var startRect: null

                            onPressed: function(mouse) {
                                var pt = cropBoxDrag.mapToItem(mainImage, mouse.x, mouse.y);
                                pressImgX = pt.x;
                                pressImgY = pt.y;
                                startRect = { x: root.cropX, y: root.cropY, w: root.cropW, h: root.cropH };
                            }

                            onPositionChanged: function(mouse) {
                                if (pressed && startRect && mainImage.width > 0 && mainImage.height > 0) {
                                    var pt = cropBoxDrag.mapToItem(mainImage, mouse.x, mouse.y);
                                    var dx = (pt.x - pressImgX) / mainImage.width;
                                    var dy = (pt.y - pressImgY) / mainImage.height;
                                    root.applyCropHandleDrag("move", startRect, dx, dy);
                                }
                            }
                        }

                        // 4 Corner + 4 Edge Crop Handles (oscillation-free mainImage-space delta + aspect lock)
                        Repeater {
                            model: [
                                { id: "tl", fx: 0.0, fy: 0.0, corner: true,  cursor: Qt.SizeFDiagCursor },
                                { id: "tr", fx: 1.0, fy: 0.0, corner: true,  cursor: Qt.SizeBDiagCursor },
                                { id: "bl", fx: 0.0, fy: 1.0, corner: true,  cursor: Qt.SizeBDiagCursor },
                                { id: "br", fx: 1.0, fy: 1.0, corner: true,  cursor: Qt.SizeFDiagCursor },
                                { id: "t",  fx: 0.5, fy: 0.0, corner: false, cursor: Qt.SizeVerCursor },
                                { id: "b",  fx: 0.5, fy: 1.0, corner: false, cursor: Qt.SizeVerCursor },
                                { id: "l",  fx: 0.0, fy: 0.5, corner: false, cursor: Qt.SizeHorCursor },
                                { id: "r",  fx: 1.0, fy: 0.5, corner: false, cursor: Qt.SizeHorCursor }
                            ]
                            delegate: Rectangle {
                                id: cropHandle
                                required property var modelData
                                visible: root.isCropMode
                                width: modelData.corner ? 14 : (modelData.fx === 0.5 ? 24 : 8)
                                height: modelData.corner ? 14 : (modelData.fy === 0.5 ? 24 : 8)
                                x: cropBox.width * modelData.fx - width / 2
                                y: cropBox.height * modelData.fy - height / 2
                                radius: modelData.corner ? 2 : 3
                                color: "#ffffff"
                                border.color: "#0b0c10"
                                border.width: 1
                                z: 5

                                MouseArea {
                                    id: handleArea
                                    anchors.fill: parent
                                    anchors.margins: -5
                                    cursorShape: cropHandle.modelData.cursor
                                    property real pressImgX: 0
                                    property real pressImgY: 0
                                    property var startRect: null

                                    onPressed: function(m) {
                                        var pt = handleArea.mapToItem(mainImage, m.x, m.y);
                                        pressImgX = pt.x;
                                        pressImgY = pt.y;
                                        startRect = { x: root.cropX, y: root.cropY, w: root.cropW, h: root.cropH };
                                    }
                                    onPositionChanged: function(m) {
                                        if (pressed && startRect && mainImage.width > 0 && mainImage.height > 0) {
                                            var pt = handleArea.mapToItem(mainImage, m.x, m.y);
                                            var dx = (pt.x - pressImgX) / mainImage.width;
                                            var dy = (pt.y - pressImgY) / mainImage.height;
                                            root.applyCropHandleDrag(cropHandle.modelData.id, startRect, dx, dy);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // TRACKPAD 2-FINGER PINCH-ZOOM & GESTURE ROTATION
        PinchHandler {
            id: pinchHandler
            target: null
            grabPermissions: PointerHandler.CanTakeOverFromItems | PointerHandler.ApprovesTakeOverByAnything

            property real startZoom: 1.0
            property real startAngle: 0.0

            onActiveChanged: {
                if (active) {
                    startZoom = root.zoomFactor;
                    startAngle = root.rotationAngle;
                } else {
                    root.clampPan();
                    root.updateNormCoordinates();
                    root.rotationChangedByUser(root.rotationAngle);
                }
            }

            onScaleChanged: {
                if (!active) return;
                var targetZoom = Math.max(0.2, Math.min(root.maxZoom, startZoom * pinchHandler.scale));
                var cx = pinchHandler.centroid.position.x;
                var cy = pinchHandler.centroid.position.y;
                root.setZoomAtPoint(cx, cy, targetZoom);
            }

            onRotationChanged: {
                if (!active) return;
                // Deadzone to prevent accidental rotation when user only intends to pinch-zoom
                if (Math.abs(pinchHandler.rotation) > 3.5) {
                    var rotOffset = pinchHandler.rotation > 0 ? (pinchHandler.rotation - 3.5) : (pinchHandler.rotation + 3.5);
                    var angle = (startAngle + rotOffset);
                    while (angle > 180.0) angle -= 360.0;
                    while (angle <= -180.0) angle += 360.0;
                    root.rotationAngle = angle;
                }
            }
        }

        // MOUSE WHEEL & TOUCHPAD ZOOM / PAN HANDLER
        WheelHandler {
            id: wheelHandler
            target: null
            grabPermissions: PointerHandler.CanTakeOverFromItems | PointerHandler.ApprovesTakeOverByAnything
            onWheel: function(event) {
                var curX = (typeof event.x !== "undefined") ? event.x
                         : (event.position ? event.position.x
                         : (wheelHandler.point ? wheelHandler.point.position.x : root.width / 2));
                var curY = (typeof event.y !== "undefined") ? event.y
                         : (event.position ? event.position.y
                         : (wheelHandler.point ? wheelHandler.point.position.y : root.height / 2));

                if (event.modifiers & (Qt.AltModifier | Qt.MetaModifier)) {
                    // Option/Alt key + wheel = smooth micro-rotation (1.5 deg per step)
                    var rotDelta = event.angleDelta.y !== 0 ? (event.angleDelta.y / 120.0) * 1.5 : (event.pixelDelta.y * 0.05);
                    var newAngle = root.rotationAngle + rotDelta;
                    while (newAngle > 180.0) newAngle -= 360.0;
                    while (newAngle <= -180.0) newAngle += 360.0;
                    root.rotationAngle = newAngle;
                    root.rotationChangedByUser(root.rotationAngle);
                } else if (event.modifiers & Qt.ShiftModifier) {
                    // Shift + wheel = horizontal pan
                    var panDelta = event.angleDelta.y !== 0 ? event.angleDelta.y : (event.pixelDelta.y !== 0 ? event.pixelDelta.y : event.pixelDelta.x);
                    root.panX += panDelta * 0.75;
                    root.clampPan();
                    root.updateNormCoordinates();
                } else {
                    // Default mouse wheel: smooth zoom in / zoom out centered at cursor position
                    var dy = event.angleDelta.y !== 0 ? (event.angleDelta.y / 120.0) : (event.pixelDelta.y / 40.0);
                    if (Math.abs(dy) > 0.001) {
                        var zoomMult = Math.pow(1.15, dy);
                        root.zoomRelativeAt(curX, curY, zoomMult);
                    } else if (event.pixelDelta.x !== 0) {
                        root.panX += event.pixelDelta.x * 0.75;
                        root.clampPan();
                        root.updateNormCoordinates();
                    }
                }
                event.accepted = true;
            }
        }

        // LEFT-BUTTON PAN (disabled during Crop/Mask/Retouch so canvas edits never pan)
        DragHandler {
            id: dragHandler
            target: null
            acceptedButtons: Qt.LeftButton
            enabled: !root.isCropMode && root.maskTool === "" && !root.retouchActive
            cursorShape: (root.zoomFactor > 1.05 || Math.abs(root.rotationAngle) > 0.5) ? (active ? Qt.ClosedHandCursor : Qt.OpenHandCursor) : Qt.ArrowCursor

            property real lastDragX: 0
            property real lastDragY: 0

            onActiveChanged: {
                if (active) {
                    lastDragX = translation.x;
                    lastDragY = translation.y;
                }
            }

            onTranslationChanged: {
                if (!active) return;
                var dx = translation.x - lastDragX;
                var dy = translation.y - lastDragY;
                lastDragX = translation.x;
                lastDragY = translation.y;

                root.panX += dx;
                root.panY += dy;
                root.clampPan();
                root.updateNormCoordinates();
            }
        }

        // MIDDLE-BUTTON PAN (always available, even while cropping, masking, or retouching)
        DragHandler {
            id: middleDragHandler
            target: null
            acceptedButtons: Qt.MiddleButton
            cursorShape: active ? Qt.ClosedHandCursor : Qt.ArrowCursor

            property real lastDragX: 0
            property real lastDragY: 0

            onActiveChanged: {
                if (active) {
                    lastDragX = translation.x;
                    lastDragY = translation.y;
                }
            }

            onTranslationChanged: {
                if (!active) return;
                var dx = translation.x - lastDragX;
                var dy = translation.y - lastDragY;
                lastDragX = translation.x;
                lastDragY = translation.y;

                root.panX += dx;
                root.panY += dy;
                root.clampPan();
                root.updateNormCoordinates();
            }
        }

        // MAC DOUBLE-TAP TO TOGGLE FIT <-> 200% ZOOM (disabled during Crop/Mask/Retouch)
        TapHandler {
            acceptedButtons: Qt.LeftButton
            enabled: !root.isCropMode && root.maskTool === "" && !root.retouchActive
            onDoubleTapped: function(event) {
                if (root.zoomFactor > 1.05 || Math.abs(root.rotationAngle) > 0.5) {
                    root.resetTransform();
                } else {
                    root.setZoomAtPoint(event.position.x, event.position.y, 2.0);
                }
            }
        }

        // Follows the pointer for the loupe
        HoverHandler {
            enabled: root.loupeActive
            onPointChanged: if (hovered) root.updateLoupe(point.position.x, point.position.y)
            onHoveredChanged: if (!hovered) root.loupeUv = null
        }

        // Full-resolution detail of the visible area, drawn 1:1 in physical pixels
        Image {
            id: detailImage
            visible: false
            x: root.detailRegion ? root.detailRegion.screen[0] : 0
            y: root.detailRegion ? root.detailRegion.screen[1] : 0
            width: root.detailRegion ? root.detailRegion.screen[2] : 0
            height: root.detailRegion ? root.detailRegion.screen[3] : 0
            asynchronous: true
            cache: false
            smooth: false
            mipmap: false
            z: 1
            // The mask overlay lives on the fitted image under this one, so the
            // detail steps aside while a mask is being edited
            opacity: root.maskTool === "" && !root.retouchActive ? 1.0 : 0.0
            onStatusChanged: {
                if (status === Image.Ready && root.detailRegion && root.detailWanted) visible = true;
            }
        }
    }

    // Compare view: another state of the edit beside the current one, both fitted
    Rectangle {
        anchors.fill: parent
        visible: root.compareActive
        color: root.surroundColor
        z: 20

        // The canvas underneath neither pans nor zooms while comparing
        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.AllButtons
            onWheel: function(wheel) { wheel.accepted = true }
        }

        RowLayout {
            anchors.fill: parent
            anchors.margins: 12
            anchors.bottomMargin: 60
            spacing: 12

            ColumnLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.preferredWidth: 1
                spacing: 6
                Flow {
                    Layout.fillWidth: true
                    spacing: 4
                    Repeater {
                        model: root.compareChoices
                        delegate: Rectangle {
                            id: choice
                            required property var modelData
                            readonly property bool isCur: root.compareChoice === modelData.id
                            width: choiceText.implicitWidth + 12
                            height: 20
                            radius: Theme.r(4)
                            color: isCur ? Theme.controlFill("selected") : (choiceMouse.containsMouse ? Theme.controlFill("hover-cursor") : Theme.controlFill("normal"))
                            border.color: isCur ? "transparent" : Theme.controlBorder("normal")
                            Text {
                                id: choiceText
                                anchors.centerIn: parent
                                text: choice.modelData.label
                                textFormat: Text.PlainText
                                font.family: Theme.monoFont
                                font.pixelSize: Theme.px(9)
                                font.weight: Font.Bold
                                color: choice.isCur ? Theme.selectedText : Theme.textMain
                            }
                            MouseArea {
                                id: choiceMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.compareChoicePicked(choice.modelData.id)
                            }
                        }
                    }
                }
                Image {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    source: root.compareActive ? root.compareImage : ""
                    fillMode: Image.PreserveAspectFit
                    asynchronous: true
                    cache: false
                    smooth: true
                    mipmap: true
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.preferredWidth: 1
                spacing: 6
                Text {
                    Layout.preferredHeight: Theme.sp(20)
                    verticalAlignment: Text.AlignVCenter
                    text: qsTr("Current edit")
                    textFormat: Text.PlainText
                    font.family: Theme.monoFont
                    font.pixelSize: Theme.px(9)
                    font.weight: Font.Bold
                    color: Theme.accent
                }
                Image {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    source: root.compareActive ? mainImage.currentSource : ""
                    fillMode: Image.PreserveAspectFit
                    asynchronous: true
                    cache: false
                    smooth: true
                    mipmap: true
                }
            }
        }
    }

    // Loupe, centred on the pointer
    Rectangle {
        id: loupe
        visible: root.loupeActive && !root.compareActive && root.loupeUv !== null && root.loupeShown !== null
        width: root.loupeSize
        height: root.loupeSize
        x: root.loupeCursor.x - width / 2
        y: root.loupeCursor.y - height / 2
        color: root.surroundColor
        border.color: Theme.borderLight
        border.width: 2
        clip: true
        z: 30

        Image {
            readonly property var shown: root.loupeShown
            source: (root.loupeActive && shown) ? shown.path : ""
            asynchronous: true
            cache: false
            smooth: false
            width: implicitWidth / root.dpr
            height: implicitHeight / root.dpr
            // The photo point under the pointer sits at the loupe's centre
            x: shown && root.loupeUv ? loupe.width / 2 - (root.loupeUv[0] - shown.region[0]) / shown.region[2] * width : 0
            y: shown && root.loupeUv ? loupe.height / 2 - (root.loupeUv[1] - shown.region[1]) / shown.region[3] * height : 0
        }
        Rectangle {
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.margins: 4
            width: oneToOne.implicitWidth + 8
            height: oneToOne.implicitHeight + 4
            radius: Theme.r(3)
            color: Qt.rgba(0, 0, 0, 0.6)
            Text {
                id: oneToOne
                anchors.centerIn: parent
                text: "1:1"
                textFormat: Text.PlainText
                font.family: Theme.monoFont
                font.pixelSize: Theme.px(9)
                color: "#ffffff"
            }
        }
    }

    // FLOATING ROTATION HUD BADGE (Appears when photo is rotated)
    Rectangle {
        id: rotationBadge
        visible: Math.abs(root.rotationAngle) > 0.4
        anchors.top: parent.top
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.topMargin: 14
        implicitHeight: Theme.sp(28)
        implicitWidth: rotRow.implicitWidth + 20
        radius: Theme.r(14)
        color: Theme.isDarkTheme ? Qt.rgba(Theme.bgDark.r, Theme.bgDark.g, Theme.bgDark.b, 0.92) : Qt.rgba(Theme.bgSurface.r, Theme.bgSurface.g, Theme.bgSurface.b, 0.96)
        border.color: Theme.borderLight
        border.width: 1
        z: 30

        RowLayout {
            id: rotRow
            anchors.centerIn: parent
            spacing: 8

            Text {
                text: Theme.iconRotate
                font.family: Theme.iconFont
                font.pixelSize: Theme.px(11)
                color: Theme.accent
            }

            Text {
                text: (root.rotationAngle > 0 ? "+" : "") + root.rotationAngle.toFixed(1) + "°"
                textFormat: Text.PlainText
                font.pixelSize: Theme.px(11)
                font.family: Theme.monoFont
                font.weight: Font.Bold
                color: Theme.textMain
            }

            Rectangle {
                implicitWidth: resetTxt.implicitWidth + 10
                implicitHeight: Theme.sp(18)
                radius: Theme.r(9)
                color: resetMouse.containsMouse ? Theme.accentHover : Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.2)

                Text {
                    font.family: Theme.fontFamily
                    id: resetTxt
                    anchors.centerIn: parent
                    text: qsTr("Reset 0°")
                    textFormat: Text.PlainText
                    font.pixelSize: Theme.px(9)
                    font.weight: Font.Bold
                    color: resetMouse.containsMouse ? Theme.onColor(Theme.accentHover) : Theme.accent
                }

                MouseArea {
                    id: resetMouse
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.resetRotation()
                }
            }
        }
    }

    // Floating view toolbar (bottom centre): rotation, zoom, surround and the view
    // aids. Drawn like an Omarchy popup; when the viewport is too narrow for its
    // labels (a tiled window, a large Omarchy font) the buttons show their icons
    component Divider: Rectangle {
        implicitWidth: 1
        implicitHeight: Theme.sp(14)
        color: Theme.border
    }
    Rectangle {
        id: viewBar
        anchors.bottom: parent.bottom
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottomMargin: Theme.sp(12)
        readonly property real fullWidth: rotLeftBtn.fullWidth + rotRightBtn.fullWidth + fitBtn.fullWidth + pct100Btn.fullWidth
            + pct200Btn.fullWidth + zoomText.implicitWidth + surroundBtn.implicitWidth + loupeBtn.fullWidth + peakingBtn.fullWidth
            + compareBtn.fullWidth + 4 + 13 * transformRow.spacing + 2 * Theme.sp(6)
        readonly property bool compact: fullWidth > root.width - 2 * Theme.sp(12)
        implicitHeight: transformRow.implicitHeight + 2 * Theme.sp(4)
        implicitWidth: transformRow.implicitWidth + 2 * Theme.sp(6)
        radius: Math.min(Theme.rounding, height / 2)
        color: Theme.popupBg
        border.color: Theme.popupBorder
        border.width: Theme.borderWidth
        z: 25
        visible: root.imageSource !== ""

        RowLayout {
            id: transformRow
            anchors.centerIn: parent
            spacing: Theme.sp(3)

            // Labelled "90°" so they do not read as undo / redo
            OmaButton {
                id: rotLeftBtn
                icon: Theme.iconRotateLeft
                text: "90°"
                accessibleName: qsTr("Rotate left")
                tip: qsTr("Rotate left")
                showLabel: !viewBar.compact
                onClicked: root.rotateStep(-90)
            }
            OmaButton {
                id: rotRightBtn
                icon: Theme.iconRotateRight
                text: "90°"
                accessibleName: qsTr("Rotate right")
                tip: qsTr("Rotate right")
                showLabel: !viewBar.compact
                onClicked: root.rotateStep(90)
            }

            Divider {}

            OmaButton {
                id: fitBtn
                text: qsTr("Fit")
                checkable: true
                checked: root.zoomFactor <= 1.05
                onClicked: root.resetZoomFit()
            }
            OmaButton {
                id: pct100Btn
                visible: !viewBar.compact
                text: "100%"
                checkable: true
                checked: Math.abs(root.pixelScale - 1.0) < 0.02
                onClicked: root.setZoomAtPoint(root.width / 2, root.height / 2, root.zoomForPixelScale(1.0))
            }
            OmaButton {
                id: pct200Btn
                visible: !viewBar.compact
                text: "200%"
                checkable: true
                checked: Math.abs(root.pixelScale - 2.0) < 0.04
                onClicked: root.setZoomAtPoint(root.width / 2, root.height / 2, root.zoomForPixelScale(2.0))
            }

            // Current zoom
            Text {
                id: zoomText
                Layout.minimumWidth: Theme.px(34)
                horizontalAlignment: Text.AlignHCenter
                text: Math.round(root.pixelScale * 100) + "%"
                textFormat: Text.PlainText
                font.pixelSize: Theme.px(10)
                font.family: Theme.monoFont
                color: Theme.textMuted
            }

            Divider {}

            // Surround: dark, middle grey or theme colour
            OmaButton {
                id: surroundBtn
                icon: "\uf042"
                text: qsTr("Surround colour")
                showLabel: false
                tip: qsTr("Surround: %1").arg(root.surround === "grey" ? qsTr("middle grey")
                    : root.surround === "theme" ? qsTr("theme colour") : qsTr("dark grey"))
                onClicked: root.surroundCycled(root.surround === "dark" ? "grey"
                    : root.surround === "grey" ? "theme" : "dark")
            }

            Divider {}

            OmaButton {
                id: loupeBtn
                icon: Theme.iconSearch
                text: qsTr("Loupe")
                showLabel: !viewBar.compact
                tip: qsTr("Loupe (L): the photo at 1:1 around the pointer")
                checkable: true
                checked: root.loupeActive
                onClicked: root.loupeActive = !root.loupeActive
            }
            OmaButton {
                id: peakingBtn
                icon: "\uf05b"
                text: qsTr("Peaking")
                showLabel: !viewBar.compact
                tip: qsTr("Focus peaking (Shift+F): marks the sharpest edges in green")
                checkable: true
                checked: root.focusPeaking
                onClicked: root.focusPeakingToggled()
            }
            OmaButton {
                id: compareBtn
                icon: "\uf24d"
                text: qsTr("Compare")
                showLabel: !viewBar.compact
                tip: qsTr("Compare (Shift+C): another state of the edit beside this one")
                checkable: true
                checked: root.compareActive
                onClicked: root.compareToggled()
            }
        }
    }

    // FLOATING TOP CROP & COMPOSITION TOOLBAR (Active in Crop Mode)
    Rectangle {
        id: cropToolbar
        visible: root.isCropMode
        anchors.top: parent.top
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.topMargin: 14
        height: Theme.sp(34)
        width: Math.min(cropRow.implicitWidth + 20, Math.max(120, root.width - 24))
        radius: Theme.r(17)
        color: Theme.isDarkTheme ? Qt.rgba(Theme.bgDark.r, Theme.bgDark.g, Theme.bgDark.b, 0.94) : Qt.rgba(Theme.bgSurface.r, Theme.bgSurface.g, Theme.bgSurface.b, 0.98)
        border.color: Theme.accent
        border.width: 1
        clip: true
        z: 35

        Flickable {
            anchors.fill: parent
            anchors.leftMargin: 10
            anchors.rightMargin: 10
            contentWidth: cropRow.implicitWidth
            contentHeight: height
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            interactive: contentWidth > width

        RowLayout {
            id: cropRow
            height: parent.height
            spacing: 6

            Text {
                text: Theme.iconCrop
                font.family: Theme.iconFont
                font.pixelSize: Theme.px(11)
                color: Theme.accent
            }

            Text {
                font.family: Theme.fontFamily
                text: qsTr("Crop")
                textFormat: Text.PlainText
                font.pixelSize: Theme.px(10)
                font.weight: Font.Bold
                color: Theme.textMain
            }

            Rectangle { implicitWidth: 1; implicitHeight: 16; color: Theme.border }

            // Aspect Presets
            property var aspects: ["Original", "1:1", "4:5", "9:16", "16:9", "Free"]
            Repeater {
                model: parent.aspects
                delegate: Rectangle {
                    implicitWidth: aspText.implicitWidth + 10
                    implicitHeight: Theme.sp(22)
                    radius: Theme.r(4)
                    property bool isCur: root.cropAspect.indexOf(modelData) !== -1
                    color: isCur ? Theme.controlFill("selected") : (aspMouse.containsMouse ? Theme.controlFill("hover-cursor") : Theme.controlFill("normal"))

                    Text {
                        font.family: Theme.fontFamily
                        id: aspText
                        anchors.centerIn: parent
                        text: modelData === "Original" ? qsTr("Original") : (modelData === "Free" ? qsTr("Free") : modelData)
                        textFormat: Text.PlainText
                        font.pixelSize: Theme.px(9)
                        font.weight: Font.DemiBold
                        color: parent.isCur ? Theme.selectedText : Theme.textMain
                    }
                    MouseArea {
                        id: aspMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.applyAspectPreset(modelData)
                    }
                }
            }

            Rectangle { implicitWidth: 1; implicitHeight: 16; color: Theme.border }

            // Flip H / Flip V toggles
            Rectangle {
                implicitWidth: flipHText.implicitWidth + 12
                implicitHeight: Theme.sp(22)
                radius: Theme.r(4)
                color: root.flipH ? Theme.controlFill("selected") : (flipHMouse.containsMouse ? Theme.controlFill("hover-cursor") : Theme.controlFill("normal"))
                Text {
                    id: flipHText
                    font.family: Theme.fontFamily
                    anchors.centerIn: parent
                    text: qsTr("Flip H")
                    textFormat: Text.PlainText
                    font.pixelSize: Theme.px(9)
                    font.weight: Font.DemiBold
                    color: root.flipH ? Theme.selectedText : Theme.textMain
                }
                MouseArea {
                    id: flipHMouse
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        root.flipH = !root.flipH;
                        root.rotationChangedByUser(root.rotationAngle);
                    }
                }
            }
            Rectangle {
                implicitWidth: flipVText.implicitWidth + 12
                implicitHeight: Theme.sp(22)
                radius: Theme.r(4)
                color: root.flipV ? Theme.controlFill("selected") : (flipVMouse.containsMouse ? Theme.controlFill("hover-cursor") : Theme.controlFill("normal"))
                Text {
                    id: flipVText
                    font.family: Theme.fontFamily
                    anchors.centerIn: parent
                    text: qsTr("Flip V")
                    textFormat: Text.PlainText
                    font.pixelSize: Theme.px(9)
                    font.weight: Font.DemiBold
                    color: root.flipV ? Theme.selectedText : Theme.textMain
                }
                MouseArea {
                    id: flipVMouse
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        root.flipV = !root.flipV;
                        root.rotationChangedByUser(root.rotationAngle);
                    }
                }
            }

            Rectangle { implicitWidth: 1; implicitHeight: 16; color: Theme.border }

            // Composition Guides Cycle
            Rectangle {
                implicitWidth: guideText.implicitWidth + 12
                implicitHeight: Theme.sp(22)
                radius: Theme.r(4)
                color: root.guideMode > 0 ? Qt.rgba(Theme.accentCyan.r, Theme.accentCyan.g, Theme.accentCyan.b, 0.2) : "transparent"
                border.color: root.guideMode > 0 ? Theme.accentCyan : Theme.border
                border.width: 1

                Text {
                    font.family: Theme.fontFamily
                    id: guideText
                    anchors.centerIn: parent
                    text: {
                        if (root.guideMode === 1) return qsTr("Grid: 3x3 Thirds");
                        if (root.guideMode === 2) return qsTr("Grid: Golden Ratio");
                        if (root.guideMode === 3) return qsTr("Grid: Golden Spiral");
                        return qsTr("Grid: Off");
                    }
                    textFormat: Text.PlainText
                    font.pixelSize: Theme.px(9)
                    font.weight: Font.DemiBold
                    color: root.guideMode > 0 ? Theme.accentCyan : Theme.textDim
                }
                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        root.guideMode = (root.guideMode + 1) % 4;
                    }
                }
            }

            // Reset Crop
            Rectangle {
                implicitWidth: Math.max(46, label1212.implicitWidth + 16)
                implicitHeight: Theme.sp(22)
                radius: Theme.r(4)
                color: rstCropMouse.containsMouse ? Theme.bgCardHover : "transparent"
                Text {
                    id: label1212
                    font.family: Theme.fontFamily
                    anchors.centerIn: parent
                    text: qsTr("Reset")
                    textFormat: Text.PlainText
                    font.pixelSize: Theme.px(9)
                    font.weight: Font.Bold
                    color: Theme.textMuted
                }
                MouseArea {
                    id: rstCropMouse
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.resetCrop()
                }
            }

            // Done Button
            Rectangle {
                implicitWidth: Math.max(46, label1236.implicitWidth + 16)
                implicitHeight: Theme.sp(22)
                radius: Theme.r(4)
                color: Theme.accent
                Text {
                    id: label1236
                    font.family: Theme.fontFamily
                    anchors.centerIn: parent
                    text: qsTr("Done")
                    textFormat: Text.PlainText
                    font.pixelSize: Theme.px(9)
                    font.weight: Font.Bold
                    color: Theme.accentText
                }
                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.isCropMode = false
                }
            }
        }
        }
    }

    // Floating Before / After Header
    RowLayout {
        LayoutMirroring.enabled: false
        LayoutMirroring.childrenInherit: true
        visible: root.isSplitView
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.margins: 14
        z: 20

        Rectangle {
            implicitWidth: beforeText.implicitWidth + 16
            implicitHeight: Theme.sp(22)
            radius: Theme.r(4)
            color: Qt.rgba(0, 0, 0, 0.75)
            Text {
                font.family: Theme.fontFamily
                id: beforeText
                anchors.centerIn: parent
                text: qsTr("ORIGINAL RAW (Before)")
                textFormat: Text.PlainText
                font.pixelSize: Theme.px(9)
                font.weight: Font.Bold
                color: "#ffffff"
            }
        }

        Item { Layout.fillWidth: true }

        Rectangle {
            implicitWidth: afterText.implicitWidth + 16
            implicitHeight: Theme.sp(22)
            radius: Theme.r(4)
            color: Qt.rgba(0, 0, 0, 0.75)
            Text {
                font.family: Theme.fontFamily
                id: afterText
                anchors.centerIn: parent
                text: qsTr("EDITED RECIPE (After)")
                textFormat: Text.PlainText
                font.pixelSize: Theme.px(9)
                font.weight: Font.Bold
                color: Theme.accent
            }
        }
    }

    // Floating Clipping Warning Badges (Top Right)
    RowLayout {
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: 14
        spacing: 6
        z: 25

        Rectangle {
            visible: root.showShadowMask
            implicitWidth: shadowClipTxt.implicitWidth + 12
            implicitHeight: Theme.sp(22)
            radius: Theme.r(4)
            color: Qt.rgba(Theme.shadowClip.r, Theme.shadowClip.g, Theme.shadowClip.b, 0.85)
            border.color: Theme.shadowClip
            border.width: 1

            Text {
                id: shadowClipTxt
                anchors.centerIn: parent
                text: qsTr("Shadow clipping")
                textFormat: Text.PlainText
                font.pixelSize: Theme.px(9)
                font.family: Theme.monoFont
                font.weight: Font.Bold
                color: "#ffffff"
            }
        }

        Rectangle {
            visible: root.showHighlightMask
            implicitWidth: highClipTxt.implicitWidth + 12
            implicitHeight: Theme.sp(22)
            radius: Theme.r(4)
            color: Qt.rgba(Theme.highlightClip.r, Theme.highlightClip.g, Theme.highlightClip.b, 0.85)
            border.color: Theme.highlightClip
            border.width: 1

            Text {
                id: highClipTxt
                anchors.centerIn: parent
                text: qsTr("Highlight clipping")
                textFormat: Text.PlainText
                font.pixelSize: Theme.px(9)
                font.family: Theme.monoFont
                font.weight: Font.Bold
                color: "#ffffff"
            }
        }
    }

    // Empty state: guide first-time users instead of showing a blank canvas
    Column {
        anchors.centerIn: parent
        spacing: 8
        visible: root.imageSource === ""
        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: Theme.iconCamera
            font.family: Theme.iconFont
            font.pixelSize: Theme.px(34)
            color: Theme.withAlpha(Theme.onColor(root.surroundColor), 0.55)
        }
        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: qsTr("Open a RAW (Ctrl+O) or drop a photo / folder here")
            textFormat: Text.PlainText
            font.family: Theme.monoFont
            font.pixelSize: Theme.px(12)
            color: Theme.withAlpha(Theme.onColor(root.surroundColor), 0.72)
        }
    }

    // Wayland & Linux Native Drag and Drop Area
    DropArea {
        id: dropArea
        anchors.fill: parent
        z: 50

        onEntered: function(drag) {
            if (drag.hasUrls) {
                drag.acceptProposedAction();
            }
        }

        onDropped: function(drop) {
            if (!drop.hasUrls || drop.urls.length === 0) return;
            var path = Host.localPath(drop.urls[0]);
            if (!path || path.trim() === "") return;

            if (Host.isDirectory(path)) {
                root.folderDropped(path);
                drop.acceptProposedAction();
                return;
            }

            var lower = path.toLowerCase();
            var exts = JSON.parse(Host.rawExtensions).concat(JSON.parse(Host.imageExtensions));
            var supported = false;
            for (var i = 0; i < exts.length; i++) {
                if (lower.endsWith("." + exts[i])) {
                    supported = true;
                    break;
                }
            }

            if (supported) {
                root.fileDropped(path);
                drop.acceptProposedAction();
            }
        }
    }

    // Visual Drop Highlight Overlay
    Rectangle {
        anchors.fill: parent
        color: Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.15)
        border.color: Theme.accent
        border.width: 3
        radius: Theme.r(8)
        visible: dropArea.containsDrag
        z: 60

        ColumnLayout {
            anchors.centerIn: parent
            spacing: 12

            Rectangle {
                Layout.alignment: Qt.AlignHCenter
                implicitWidth: 64
                implicitHeight: 64
                radius: 32
                color: Qt.rgba(0, 0, 0, 0.6)
                border.color: Theme.accent
                border.width: 2

                Text {
                    anchors.centerIn: parent
                    text: Theme.iconFolder
                    font.family: Theme.iconFont
                    font.pixelSize: Theme.px(28)
                    color: Theme.accent
                }
            }

            Text {
                text: qsTr("Drop RAW Photo or Folder to Open")
                textFormat: Text.PlainText
                font.pixelSize: Theme.px(14)
                font.weight: Font.Bold
                font.family: Theme.monoFont
                color: Theme.textMain
                Layout.alignment: Qt.AlignHCenter
            }
        }
    }

    onWidthChanged: { updateNormCoordinates(); scheduleDetail(); }
    onHeightChanged: { updateNormCoordinates(); scheduleDetail(); }
}
