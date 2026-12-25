#import "QuartzAdapter.h"
BOOL isControlModifiable, isGrabbing;

NSString *qcDirectory(void) {
    NSString *path=[NSSearchPathForDirectoriesInDomains(NSDocumentDirectory,NSUserDomainMask,YES).firstObject stringByAppendingPathComponent:@"controlmap"];
    [NSFileManager.defaultManager createDirectoryAtPath:path withIntermediateDirectories:YES attributes:nil error:nil];
    return path;
}
void qcError(NSString *title,NSString *message) {
    quartz_probe_event([NSString stringWithFormat:@"CONTROLS %@ %@",title,message]);
}
CGRect getSafeArea(CGRect screenBounds) {
    UIEdgeInsets safeArea = UIEdgeInsetsFromString([NSUserDefaults.standardUserDefaults stringForKey:@"QuartzInsets"] ?: NSStringFromUIEdgeInsets(getDefaultSafeArea()));
    if (screenBounds.size.width < screenBounds.size.height) {
        safeArea = UIEdgeInsetsMake(safeArea.right, safeArea.top, safeArea.left, safeArea.bottom);
    }
    return UIEdgeInsetsInsetRect(screenBounds, safeArea);
}

void setSafeArea(CGSize screenSize, CGRect frame) {
    UIEdgeInsets safeArea;
    // TODO: make safe area consistent across opposite orientations?
    if (screenSize.width < screenSize.height) {
        safeArea = UIEdgeInsetsMake(
            frame.origin.x,
            screenSize.height - CGRectGetMaxY(frame),
            screenSize.width - CGRectGetMaxX(frame),
            frame.origin.y);
    } else {
        safeArea = UIEdgeInsetsMake(
            frame.origin.y,
            frame.origin.x,
            screenSize.height - CGRectGetMaxY(frame),
            screenSize.width - CGRectGetMaxX(frame));
    }
    [NSUserDefaults.standardUserDefaults setObject:NSStringFromUIEdgeInsets(safeArea) forKey:@"QuartzInsets"];
}

UIEdgeInsets getDefaultSafeArea() {
    UIEdgeInsets safeArea = UIApplication.sharedApplication.windows.firstObject.safeAreaInsets;
    CGSize screenSize = UIScreen.mainScreen.bounds.size;
    if (screenSize.width < screenSize.height) {
        safeArea.left = safeArea.top;
        safeArea.right = safeArea.bottom;
    }
    safeArea.top = safeArea.bottom = 0;
    return safeArea;
}

NSString *qcString(NSString *key) {
    static NSDictionary *labels;
    if(!labels) {
        BOOL zh=[NSLocale.preferredLanguages.firstObject hasPrefix:@"zh"];
        labels=@{
            @"custom_controls.button_edit.forward_lock":zh?@"Forward lock":@"Forward lock",
            @"custom_controls.button_edit.name":zh?@"名称":@"Name",
            @"custom_controls.button_edit.size":zh?@"大小":@"Size",
            @"custom_controls.button_edit.mapping":zh?@"映射":@"Mapping",
            @"custom_controls.button_edit.orientation":zh?@"方向":@"Orientation",
            @"custom_controls.button_edit.toggleable":zh?@"可切换":@"Toggleable",
            @"custom_controls.button_edit.mouse_pass":zh?@"鼠标穿透":@"Mouse pass",
            @"custom_controls.button_edit.swipeable":zh?@"可滑动":@"Swipeable",
            @"custom_controls.button_edit.bg_color":zh?@"背景颜色":@"Background color",
            @"custom_controls.button_edit.stroke_width":zh?@"边框宽度 (%)":@"Stroke width (dp)",
            @"custom_controls.button_edit.stroke_color":zh?@"边框颜色":@"Stroke color",
            @"custom_controls.button_edit.corner_radius":zh?@"圆角半径 (%)":@"Corner radius (%)",
            @"custom_controls.button_edit.opacity":zh?@"不透明度 (%)：":@"Opacity (%)",
            @"custom_controls.button_edit.visibility":zh?@"Visibility":@"Visibility",
            @"custom_controls.button_menu.add_subbutton":zh?@"添加子按钮":@"Add sub-button",
            @"custom_controls.control_menu.discard_changes":zh?@"取消更改":@"Discard changes",
            @"custom_controls.control_menu.exit":zh?@"退出":@"Exit",
            @"custom_controls.control_menu.exit.warn":zh?@"您将会退出且不保存任何更改。":@"You are about to exit without saving changes.",
            @"custom_controls.control_menu.save":zh?@"保存":@"Save",
            @"custom_controls.control_menu.save.error.json":zh?@"JSON 文件错误":@"JSON error",
            @"custom_controls.control_menu.save.error.write":zh?@"保存按键布局时发生错误":@"Error saving file",
            @"custom_controls.control_menu.load":zh?@"加载":@"Load",
            @"custom_controls.control_menu.make_default":zh?@"设置游戏默认的按键布局":@"Make default",
            @"custom_controls.control_menu.safe_area":zh?@"安全区域":@"Safe area",
            @"custom_controls.control_menu.add_button":zh?@"添加按键":@"Add button",
            @"custom_controls.control_menu.add_drawer":zh?@"添加组合键":@"Add drawer",
            @"custom_controls.control_menu.add_joystick":zh?@"Add joystick":@"Add joystick",
            @"custom_controls.error.incompatible":zh?@"此控件版本（代码 %d）在当前启动器版本中尚未实现。":@"This control version (code %d) is not implemented in this launcher build.",
            @"custom_controls.hint":zh?@"长按屏幕上的任意位置以获取更多选项":@"Long-press anywhere on screen for more options",
        };
    }
    return labels[key] ?: key;
}
