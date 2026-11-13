#!/usr/bin/env python3
"""Generate the committed Xcode project, no third-party generator required."""
import hashlib, json, plistlib
from pathlib import Path
R=Path(__file__).resolve().parents[1]
def ID(s):return hashlib.sha1(s.encode()).hexdigest()[:24].upper()
objects={}
def add(key,text):objects[ID(key)]=text;return ID(key)
def arr(xs):return '('+','.join(xs)+',)' if xs else '()'
def q(s):return json.dumps(s,ensure_ascii=False)
shared=['Shared/EnergySnapshot.swift','Shared/SharedStore.swift','Shared/EnergyViews.swift','Shared/CloudConfig.swift','Shared/CloudClient.swift','Shared/Modbus.swift','Shared/GridEventMonitor.swift','Shared/OutageActivityAttributes.swift','Shared/OutageActivityViews.swift']
app=['App/GlassEnergyApp.swift','App/LocalCollector.swift','App/OutageActivityController.swift']+shared
widget=['Widget/GlassEnergyWidget.swift','Widget/OutageLiveActivity.swift']+shared
resources=['App/registers.json','App/Assets.xcassets','App/PrivacyInfo.xcprivacy']
allfiles=sorted(set(app+widget+resources+['App/Info.plist','Widget/Info.plist','App/GlassEnergy.entitlements','Widget/GlassEnergy.entitlements']))
for path in allfiles:
 kind='sourcecode.swift' if path.endswith('.swift') else 'folder.assetcatalog' if path.endswith('.xcassets') else 'text.json' if path.endswith('.json') else 'text.plist.xml'
 add('file:'+path,f'{{isa=PBXFileReference; lastKnownFileType={q(kind)}; path={q(path)}; sourceTree="<group>";}}')
for target,product,kind in [('App','GlassEnergy.app','wrapper.application'),('Widget','GlassEnergyWidget.appex','wrapper.app-extension')]:
 add('product:'+target,f'{{isa=PBXFileReference; explicitFileType={q(kind)}; includeInIndex=0; path={q(product)}; sourceTree=BUILT_PRODUCTS_DIR;}}')
 for phase,files in [('Sources',app if target=='App' else widget),('Resources',resources if target=='App' else [])]:
  builds=[]
  for path in files:
   builds.append(add('build:'+target+path,f'{{isa=PBXBuildFile; fileRef={ID("file:"+path)};}}'))
  add('phase:'+target+phase,f'{{isa=PBX{phase}BuildPhase; buildActionMask=2147483647; files={arr(builds)}; runOnlyForDeploymentPostprocessing=0;}}')
 add('phase:'+target+'Frameworks','{isa=PBXFrameworksBuildPhase; buildActionMask=2147483647; files=(); runOnlyForDeploymentPostprocessing=0;}')
add('embed-file',f'{{isa=PBXBuildFile; fileRef={ID("product:Widget")}; settings={{ATTRIBUTES=(RemoveHeadersOnCopy,);}};}}')
add('embed',f'{{isa=PBXCopyFilesBuildPhase; buildActionMask=2147483647; dstPath=""; dstSubfolderSpec=13; files=({ID("embed-file")},); name="Embed App Extensions"; runOnlyForDeploymentPostprocessing=0;}}')
add('proxy',f'{{isa=PBXContainerItemProxy; containerPortal={ID("project")}; proxyType=1; remoteGlobalIDString={ID("target:Widget")}; remoteInfo=GlassEnergyWidget;}}')
add('dependency',f'{{isa=PBXTargetDependency; target={ID("target:Widget")}; targetProxy={ID("proxy")};}}')
for target in ['Project','App','Widget']:
 configs=[]
 for config in ['Debug','Release']:
  settings={'IPHONEOS_DEPLOYMENT_TARGET':'17.0','SDKROOT':'iphoneos','SWIFT_VERSION':'5.0','CLANG_ENABLE_MODULES':'YES','SWIFT_OPTIMIZATION_LEVEL':'-Onone' if config=='Debug' else '-O','DEBUG_INFORMATION_FORMAT':'dwarf' if config=='Debug' else 'dwarf-with-dsym','ENABLE_TESTABILITY':'YES' if config=='Debug' else 'NO'}
  if target!='Project':
   settings.update({'PRODUCT_BUNDLE_IDENTIFIER':'com.glassenergy.home'+('.widget' if target=='Widget' else ''),'PRODUCT_NAME':'GlassEnergyWidget' if target=='Widget' else 'GlassEnergy','INFOPLIST_FILE':target+'/Info.plist','CODE_SIGN_ENTITLEMENTS':target+'/GlassEnergy.entitlements','CODE_SIGN_STYLE':'Automatic','TARGETED_DEVICE_FAMILY':'1','SUPPORTED_PLATFORMS':'iphoneos iphonesimulator','LD_RUNPATH_SEARCH_PATHS':'$(inherited) @executable_path/Frameworks'+(' @executable_path/../../Frameworks' if target=='Widget' else ''),'SKIP_INSTALL':'YES' if target=='Widget' else 'NO'})
   if target=='Widget':settings['APPLICATION_EXTENSION_API_ONLY']='YES'
   else:settings['ASSETCATALOG_COMPILER_APPICON_NAME']='AppIcon'
  configs.append(add('config:'+target+config,'{isa=XCBuildConfiguration; buildSettings={'+''.join(f'{k}={q(v)};' for k,v in settings.items())+'}; name='+config+';}'))
 add('configlist:'+target,f'{{isa=XCConfigurationList; buildConfigurations={arr(configs)}; defaultConfigurationIsVisible=0; defaultConfigurationName=Release;}}')
for target in ['App','Widget']:
 phases=[ID('phase:'+target+p) for p in ['Sources','Frameworks','Resources']]+([ID('embed')] if target=='App' else [])
 add('target:'+target,f'{{isa=PBXNativeTarget; buildConfigurationList={ID("configlist:"+target)}; buildPhases={arr(phases)}; buildRules=(); dependencies={arr([ID("dependency")] if target=="App" else [])}; name={"GlassEnergy" if target=="App" else "GlassEnergyWidget"}; productName={"GlassEnergy" if target=="App" else "GlassEnergyWidget"}; productReference={ID("product:"+target)}; productType={q("com.apple.product-type.application" if target=="App" else "com.apple.product-type.app-extension")};}}')
add('products',f'{{isa=PBXGroup; children={arr([ID("product:App"),ID("product:Widget")])}; name=Products; sourceTree="<group>";}}')
add('root',f'{{isa=PBXGroup; children={arr([ID("file:"+p) for p in allfiles]+[ID("products")])}; sourceTree="<group>";}}')
add('project',f'{{isa=PBXProject; attributes={{BuildIndependentTargetsInParallel=YES; LastUpgradeCheck=1600; TargetAttributes={{{ID("target:App")}={{SystemCapabilities={{com.apple.ApplicationGroups.iOS={{enabled=1;}};}};}};{ID("target:Widget")}={{SystemCapabilities={{com.apple.ApplicationGroups.iOS={{enabled=1;}};}};}};}};}}; buildConfigurationList={ID("configlist:Project")}; compatibilityVersion="Xcode 14.0"; developmentRegion=ru; hasScannedForEncodings=0; knownRegions=(ru,en,Base,); mainGroup={ID("root")}; productRefGroup={ID("products")}; projectDirPath=""; projectRoot=""; targets={arr([ID("target:App"),ID("target:Widget")])};}}')
project=R/'GlassEnergy.xcodeproj';project.mkdir(exist_ok=True)
(project/'project.pbxproj').write_text('// !$*UTF8*$!\n{archiveVersion=1; classes={}; objectVersion=56; objects={\n'+''.join(k+'='+v+';\n' for k,v in objects.items())+'};rootObject='+ID('project')+';}\n')
scheme=project/'xcshareddata/xcschemes';scheme.mkdir(parents=True,exist_ok=True)
(scheme/'GlassEnergy.xcscheme').write_text(f'''<?xml version="1.0" encoding="UTF-8"?>
<Scheme LastUpgradeVersion="1600" version="1.3"><BuildAction parallelizeBuildables="YES" buildImplicitDependencies="YES"><BuildActionEntries><BuildActionEntry buildForTesting="YES" buildForRunning="YES" buildForProfiling="YES" buildForArchiving="YES" buildForAnalyzing="YES"><BuildableReference BuildableIdentifier="primary" BlueprintIdentifier="{ID('target:App')}" BuildableName="GlassEnergy.app" BlueprintName="GlassEnergy" ReferencedContainer="container:GlassEnergy.xcodeproj"/></BuildActionEntry></BuildActionEntries></BuildAction><LaunchAction buildConfiguration="Debug" selectedDebuggerIdentifier="Xcode.DebuggerFoundation.Debugger.LLDB" selectedLauncherIdentifier="Xcode.IDEFoundation.Launcher.LLDB" launchStyle="0" useCustomWorkingDirectory="NO" ignoresPersistentStateOnLaunch="NO" debugDocumentVersioning="YES" debugServiceExtension="internal" allowLocationSimulation="YES"><BuildableProductRunnable runnableDebuggingMode="0"><BuildableReference BuildableIdentifier="primary" BlueprintIdentifier="{ID('target:App')}" BuildableName="GlassEnergy.app" BlueprintName="GlassEnergy" ReferencedContainer="container:GlassEnergy.xcodeproj"/></BuildableProductRunnable></LaunchAction><ProfileAction buildConfiguration="Release" shouldUseLaunchSchemeArgsEnv="YES" savedToolIdentifier="" useCustomWorkingDirectory="NO" debugDocumentVersioning="YES"/><AnalyzeAction buildConfiguration="Debug"/><ArchiveAction buildConfiguration="Release" revealArchiveInOrganizer="YES"/></Scheme>''')
base={'CFBundleDevelopmentRegion':'ru','CFBundleExecutable':'$(EXECUTABLE_NAME)','CFBundleIdentifier':'$(PRODUCT_BUNDLE_IDENTIFIER)','CFBundleInfoDictionaryVersion':'6.0','CFBundleName':'$(PRODUCT_NAME)','CFBundleShortVersionString':'0.6.0','CFBundleVersion':'7','GlassEnergyAppGroup':'group.com.glassenergy.home','NSAppTransportSecurity':{'NSAllowsArbitraryLoads':True}}
for target in ['App','Widget']:
 info=dict(base);info['CFBundleDisplayName']='Glass Energy';info['CFBundlePackageType']='APPL' if target=='App' else 'XPC!'
 if target=='App':
  info.update({'NSSupportsLiveActivities':True,'LSRequiresIPhoneOS':True,'NSLocalNetworkUsageDescription':'Подключение к вашему Wi‑Fi-логгеру инвертора для чтения показаний в домашней сети.','UILaunchScreen':{},'UISupportedInterfaceOrientations':['UIInterfaceOrientationPortrait'],'CFBundleURLTypes':[{'CFBundleURLSchemes':['glassenergy']}],'UIApplicationSceneManifest':{'UIApplicationSupportsMultipleScenes':False}})
 else:info['NSExtension']={'NSExtensionPointIdentifier':'com.apple.widgetkit-extension'}
 (R/target/'Info.plist').write_bytes(plistlib.dumps(info))
 (R/target/'GlassEnergy.entitlements').write_bytes(plistlib.dumps({'com.apple.security.application-groups':['group.com.glassenergy.home']}))
(R/'App/PrivacyInfo.xcprivacy').write_bytes(plistlib.dumps({'NSPrivacyTracking':False,'NSPrivacyTrackingDomains':[],'NSPrivacyCollectedDataTypes':[],'NSPrivacyAccessedAPITypes':[{'NSPrivacyAccessedAPIType':'NSPrivacyAccessedAPICategoryUserDefaults','NSPrivacyAccessedAPITypeReasons':['CA92.1']}]}))
print(project)

