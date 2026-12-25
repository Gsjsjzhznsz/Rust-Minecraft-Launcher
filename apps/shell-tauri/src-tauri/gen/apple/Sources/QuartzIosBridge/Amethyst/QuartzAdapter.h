#pragma once
#import <UIKit/UIKit.h>
#import "../QuartzControls.h"
#import "../QuartzLog.h"
extern BOOL isControlModifiable, isGrabbing;
NSString *qcDirectory(void);
NSString *qcString(NSString *key);
void qcError(NSString *title,NSString *message);
void generateClassicControl(void);
CGRect getSafeArea(CGRect bounds);
UIEdgeInsets getDefaultSafeArea(void);
void setSafeArea(CGSize size,CGRect frame);
#define localize(k,ignored) qcString(k)
#define showDialog qcError
#define getPrefFloat(k) 100.0
#define getPrefObject(k) @100
#define dpToPx(n) ((n)*UIScreen.mainScreen.scale)
#define MathUtils_dist(a,b,c,d) hypot((a)-(c),(b)-(d))
#define clamp(x,a,b) MIN(MAX((x),(a)),(b))
#define SPECIALBTN_KEYBOARD -1
#define SPECIALBTN_TOGGLECTRL -2
#define SPECIALBTN_MOUSEPRI -3
#define SPECIALBTN_MOUSESEC -4
#define SPECIALBTN_VIRTUALMOUSE -5
#define SPECIALBTN_MOUSEMID -6
#define SPECIALBTN_SCROLLUP -7
#define SPECIALBTN_SCROLLDOWN -8
NSString *qcActiveLayout(void);
void qcActivateLayout(NSString *file);
