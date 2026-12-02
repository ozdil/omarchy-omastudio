#pragma once

#include <QtCore/QString>

/// Sets the Qt Quick Controls 2 style via `QQuickStyle::setStyle()`.
/// Must be called after `QGuiApplication::new()` (overriding any style forced by
/// platform theme plugins such as Omarchy 4.6's `qtengine 0.2.4`) and before
/// `QQmlApplicationEngine::new()` loads `QtQuick.Controls`.
void set_quick_controls_style(const QString &style);

/// Returns the currently resolved Qt Quick Controls 2 style name via `QQuickStyle::name()`.
QString quick_controls_style_name();
