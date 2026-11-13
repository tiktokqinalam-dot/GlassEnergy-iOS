use std::{env,path::PathBuf,process::Command};
fn main(){
 println!("cargo:rerun-if-changed=GlassEnergy.ico");
 if env::var("CARGO_CFG_TARGET_OS").as_deref()!=Ok("windows"){return;}
 let out=PathBuf::from(env::var_os("OUT_DIR").unwrap());
 let icon=PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("GlassEnergy.ico");
 let source=out.join("GlassEnergy.rc");
 let rc=format!(r#"1 ICON "{}"
1 VERSIONINFO
FILEVERSION 4,0,0,0
PRODUCTVERSION 4,0,0,0
FILEOS 0x40004
FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904B0"
  BEGIN
   VALUE "CompanyName", "Glass Energy\0"
   VALUE "FileDescription", "Glass Energy\0"
   VALUE "FileVersion", "4.0.0\0"
   VALUE "InternalName", "GlassEnergy\0"
   VALUE "OriginalFilename", "GlassEnergy.exe\0"
   VALUE "ProductName", "Glass Energy\0"
   VALUE "ProductVersion", "4.0.0\0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x409, 1200
 END
END
"#,icon.to_string_lossy().replace('\\',"/"));
 std::fs::write(&source,rc).unwrap();
 if env::var("CARGO_CFG_TARGET_ENV").as_deref()==Ok("msvc"){
  let base=PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
  let mut candidates:Vec<_>=std::fs::read_dir(base).unwrap().flatten().map(|e|e.path().join("x64/rc.exe")).filter(|p|p.is_file()).collect();
  candidates.sort();let compiler=candidates.last().expect("Windows resource compiler");let resource=out.join("GlassEnergy.res");
  assert!(Command::new(compiler).arg("/nologo").arg("/fo").arg(&resource).arg(&source).status().unwrap().success(),"resource compilation failed");
  println!("cargo:rustc-link-arg={}",resource.display());
 }else{
  let object=out.join("GlassEnergy.o");let mut c=Command::new("x86_64-w64-mingw32-windres");
  c.arg("-i").arg(&source).arg("-o").arg(&object).args(["-O","coff"]);
  if cfg!(target_os="linux"){c.arg("--preprocessor=/usr/bin/cpp");}
  assert!(c.status().unwrap().success(),"resource compilation failed");
  println!("cargo:rustc-link-arg={}",object.display());
 }
}
