import UIKit

final class RootTabBarController: UITabBarController {
    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = QZTheme.background

        let home = UINavigationController(rootViewController: HomeViewController())
        home.tabBarItem = UITabBarItem(title: "主页", image: UIImage(systemName: "house.fill"), tag: 0)

        let versions = UINavigationController(rootViewController: VersionsViewController())
        versions.tabBarItem = UITabBarItem(title: "版本", image: UIImage(systemName: "square.stack.3d.up.fill"), tag: 1)

        let accounts = UINavigationController(rootViewController: AccountsViewController())
        accounts.tabBarItem = UITabBarItem(title: "账户", image: UIImage(systemName: "person.crop.circle"), tag: 2)

        let logs = UINavigationController(rootViewController: LogsViewController())
        logs.tabBarItem = UITabBarItem(title: "日志", image: UIImage(systemName: "doc.text"), tag: 3)

        let settings = UINavigationController(rootViewController: SettingsViewController())
        settings.tabBarItem = UITabBarItem(title: "设置", image: UIImage(systemName: "gearshape"), tag: 4)

        viewControllers = [home, versions, accounts, logs, settings]
        tabBar.tintColor = QZTheme.accent
        selectedIndex = 0
        [home, versions, accounts, logs, settings].forEach { QZTheme.apply(to: $0) }
    }
}
