import UIKit

@objc(AppDelegate)
final class AppDelegate: UIResponder, UIApplicationDelegate {
    var window: UIWindow?

    func application(_ application: UIApplication,
                     didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        let window = UIWindow(frame: UIScreen.main.bounds)
        window.backgroundColor = QZTheme.background
        self.window = window

        do {
            try AppEnvironment.shared.bootstrap()
        } catch {
            // 初始化失败也先显示 UI，页面内可重试/看错误。
            NSLog("[QuartzUIKit] bootstrap failed: \(error)")
        }

        if AppEnvironment.shared.hasAccount {
            showMain()
        } else {
            showLogin()
        }
        window.makeKeyAndVisible()
        return true
    }

    func showLogin() {
        let vc = LoginViewController()
        let nav = UINavigationController(rootViewController: vc)
        QZTheme.apply(to: nav)
        window?.rootViewController = nav
    }

    func showMain() {
        let tabs = RootTabBarController()
        window?.rootViewController = tabs
    }
}
