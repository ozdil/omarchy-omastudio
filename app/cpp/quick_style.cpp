#include "quick_style.h"

#include <QtQuickControls2/QQuickStyle>

void set_quick_controls_style(const QString &style) {
    QQuickStyle::setStyle(style);
}

QString quick_controls_style_name() {
    return QQuickStyle::name();
}
