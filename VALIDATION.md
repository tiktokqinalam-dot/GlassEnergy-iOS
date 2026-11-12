# Проверки этой версии

Выполнено в Linux:

- Swift 6.2.1: `swift test`, 6 тестов, 0 ошибок.
- Все Swift-файлы: `swiftc -frontend -parse`, без синтаксических ошибок.
- Xcode project: прочитан независимым OpenStep/PBX parser, содержит приложение и расширение, общий scheme и зависимость embedding.
- Info.plist, entitlements, privacy manifest: разобраны plistlib, ID группы совпадают.
- Workflow: разобран YAML parser, shell-script прошёл bash -n.

Не выполнено:

- Type checking и сборка SwiftUI/Network/WidgetKit с iOS SDK.
- Симулятор iOS и установка на iPhone.
- Связь этой iOS-реализации с настоящим логгером.
- Переподпись AltStore и доступ к App Group после неё.
- Запуск GitHub Actions и создание настоящей .ipa.

При сборке на macOS workflow сначала скомпилирует приложение и расширение для симулятора, затем проверит ядро и соберёт arm64 IPA. Возможные ошибки сборки iOS нельзя исключить до выполнения этого шага. Протокол перенесён из проверенной Rust-реализации; это не заменяет тестирование iOS на оборудовании.
