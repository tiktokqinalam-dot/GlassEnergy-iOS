use crate::{
    battery::{self, Projection},
    monitor::{Config, Monitor, SCHEMA, Sample, State, mode, now},
};
use egui::{Align2, Color32, FontFamily, FontId, Pos2, Rect, Sense, Shape, Stroke, pos2, vec2};
use std::{
    fs,
    io::Write,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Overview,
    History,
    Device,
    Settings,
}
#[derive(Clone, Copy)]
struct Palette {
    ink: Color32,
    muted: Color32,
    faint: Color32,
    stroke: Color32,
    card: Color32,
    accent: Color32,
    blue: Color32,
    amber: Color32,
    hover: Color32,
}
pub struct GlassApp {
    pub monitor: Monitor,
    pub settings: Config,
    pub acrylic: bool,
    tab: Tab,
    device_tab: usize,
    hours: f64,
    maximized: bool,
    ip_edit: String,
    pn_edit: String,
    message: String,
    confirm_full: bool,
    confirm_empty: bool,
    warnings_expanded: bool,
    cloud_code: String,
    cloud_name: String,
}
impl GlassApp {
    pub fn new(mut monitor: Monitor) -> Self {
        let mut settings = monitor.config.clone();
        if settings.theme_revision < 2 {
            settings.dark = true;
            settings.theme_revision = 2;
            let _ = monitor.save_config(&settings);
            monitor.config = settings.clone();
        }
        let needs_connection =
            settings.server_mode && settings.cloud.is_none() && !monitor.state.lock().unwrap().demo;
        Self {
            ip_edit: settings.ip.clone(),
            pn_edit: settings.pn.clone(),
            monitor,
            settings,
            acrylic: false,
            tab: if needs_connection { Tab::Settings } else { Tab::Overview },
            device_tab: 0,
            hours: 6.,
            maximized: false,
            message: String::new(),
            confirm_full: false,
            confirm_empty: false,
            warnings_expanded: false,
            cloud_code: String::new(),
            cloud_name: "Мой сервер".into(),
        }
    }
    fn colors(&self) -> Palette {
        if self.settings.dark {
            Palette {
                ink: rgb(246, 246, 248),
                muted: rgb(175, 174, 180),
                faint: rgb(140, 139, 147),
                stroke: Color32::from_white_alpha(17),
                card: rgb(19, 20, 23),
                accent: rgb(249, 113, 63),
                blue: rgb(164, 166, 174),
                amber: rgb(239, 154, 87),
                hover: rgb(34, 35, 39),
            }
        } else {
            Palette {
                ink: rgb(27, 36, 49),
                muted: rgb(78, 94, 114),
                faint: rgb(100, 114, 132),
                stroke: Color32::from_white_alpha(168),
                card: Color32::from_white_alpha((105. + self.settings.opacity * 85.) as u8),
                accent: rgb(191, 74, 32),
                blue: rgb(84, 126, 188),
                amber: rgb(167, 130, 65),
                hover: Color32::from_white_alpha(75),
            }
        }
    }
    pub fn show(&mut self, ctx: &egui::Context) {
        if ctx.style().visuals.dark_mode != self.settings.dark { ctx.set_visuals(theme_visuals(self.settings.dark)); }
        let p=self.colors(); let state=self.monitor.state.lock().unwrap().clone();
        ctx.request_repaint_after(Duration::from_millis(100));
        self.background(ctx,p); self.titlebar(ctx,p); self.dock(ctx,p);
        egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(28,12))).show(ctx,|ui|{
            let height=ui.available_height();
            egui::ScrollArea::vertical().id_salt(("page",self.tab as u8)).auto_shrink([false,false]).show(ui,|ui|{
                self.header(ui,&state,p);
                if !state.demo && !state.error.is_empty() { banner(ui,&state.error,p); }
                match self.tab {
                    Tab::Overview=>self.overview(ui,&state,p,(height-88.).max(450.)),
                    Tab::History=>self.history(ui,&state,p),
                    Tab::Device=>{ if state.faults.get("warning_code").is_some_and(|v|*v!=0.) { self.warning_notice(ui,state.faults["warning_code"] as u32,p); } self.device(ui,&state,p); },
                    Tab::Settings=>self.settings_page(ui,&state,p),
                }
            });
        });
    }
    pub fn preview_tab(&mut self, name:&str) { self.tab=match name {"history"=>Tab::History,"device"=>Tab::Device,"settings"=>Tab::Settings,_=>Tab::Overview}; }
    fn dock(&mut self,ctx:&egui::Context,p:Palette) {
        egui::TopBottomPanel::bottom("glass_navigation").exact_height(88.).show_separator_line(false).frame(egui::Frame::NONE).show(ctx,|ui|{
            let width=(ui.available_width()-48.).min(680.);
            let r=Rect::from_center_size(pos2(ui.max_rect().center().x,ui.max_rect().top()+39.),vec2(width,66.));
            ui.painter().rect_filled(r.translate(vec2(0.,3.)),33.,Color32::from_black_alpha(35));
            gradient_box(ui.painter(),r,33.,if self.settings.dark{rgb_a(55,57,64,235)}else{rgb_a(255,255,255,220)},if self.settings.dark{rgb_a(27,29,34,245)}else{rgb_a(226,233,242,240)});
            ui.painter().rect_stroke(r,33.,Stroke::new(1.,if self.settings.dark{Color32::from_white_alpha(40)}else{Color32::from_white_alpha(210)}),egui::StrokeKind::Inside);
            for (i,(tab,label,icon)) in [(Tab::Overview,"Обзор","home"),(Tab::History,"История","chart"),(Tab::Device,"Станция","chip"),(Tab::Settings,"Настройки","settings")].into_iter().enumerate(){
                let b=Rect::from_min_size(r.min+vec2(5.+i as f32*(width-10.)/4.,5.),vec2((width-10.)/4.,56.));
                let response=ui.interact(b,ui.id().with(("tab",i)),Sense::click()).on_hover_text(label);
                let selected=self.tab==tab;
                let animation=ctx.animate_bool_with_time(ui.id().with(("selected",i)),selected,0.18);
                if animation>0.01 { ui.painter().rect_filled(b,28.,p.accent.gamma_multiply(animation*0.16)); }
                else if response.hovered(){ui.painter().rect_filled(b,28.,p.hover);}
                let ink=if selected{p.accent}else{p.muted};
                draw_icon(ui.painter(),b.center_top()+vec2(0.,17.),icon,ink,21.);
                ui.painter().text(b.center_top()+vec2(0.,35.),Align2::CENTER_TOP,label,medium(12.),ink);
                if response.clicked(){self.tab=tab;}
            }
        });
    }

    fn warning_notice(&mut self, ui: &mut egui::Ui, mask: u32, p: Palette) {
        let labels = crate::diagnostics::warnings(mask);
        let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 42.), Sense::click());
        let fill = if self.settings.dark {
            rgb(34, 26, 21)
        } else {
            rgb(248, 233, 214)
        };
        ui.painter().rect_filled(r, 9., fill);
        ui.painter().rect_stroke(
            r,
            9.,
            Stroke::new(1_f32, p.amber.gamma_multiply(0.22)),
            egui::StrokeKind::Inside,
        );
        ui.painter().circle_stroke(
            r.left_center() + vec2(20., 0.),
            7.,
            Stroke::new(1.4_f32, p.amber),
        );
        ui.painter().text(
            r.left_center() + vec2(20., 0.),
            Align2::CENTER_CENTER,
            "!",
            semi(10.),
            p.amber,
        );
        ui.painter().text(
            r.left_center() + vec2(37., 0.),
            Align2::LEFT_CENTER,
            format!("Предупреждения инвертора: {}", labels.len()),
            medium(14.),
            p.ink,
        );
        ui.painter().text(
            r.right_center() - vec2(15., 0.),
            Align2::RIGHT_CENTER,
            if self.warnings_expanded {
                "Скрыть  −"
            } else {
                "Подробнее  +"
            },
            medium(12.),
            p.amber,
        );
        if response.clicked() {
            self.warnings_expanded = !self.warnings_expanded;
        }
        if self.warnings_expanded {
            ui.add_space(5.);
            egui::Frame::NONE.fill(p.card).corner_radius(8).inner_margin(14).show(ui,|ui|{
                ui.set_min_width((r.width()-28.).max(100.));
                for label in &labels {ui.label(egui::RichText::new(format!("• {label}")).font(regular(14.)).color(p.muted));}
                ui.label(egui::RichText::new(format!("Маска предупреждений: {mask}. Неизвестные флаги показаны без предположений о причине.")).font(regular(12.)).color(p.faint));
            });
        }
        ui.add_space(14.);
    }
    fn titlebar(&mut self, ctx: &egui::Context, _p: Palette) {
        egui::TopBottomPanel::top("titlebar")
            .show_separator_line(false)
            .exact_height(34.)
            .frame(
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(18, 3))
                    .stroke(Stroke::NONE),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (_r, response) = ui.allocate_exact_size(
                        vec2((ui.available_width() - 139.).max(20.), 28.),
                        Sense::click_and_drag(),
                    );
                    if response.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if response.double_clicked() {
                        self.maximized = !self.maximized;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(self.maximized));
                    }
                    for (i, symbol) in ["—", "□", "×"].into_iter().enumerate() {
                        if ui
                            .add_sized(
                                [35., 28.],
                                egui::Button::new(egui::RichText::new(symbol).size(16.))
                                    .frame(false),
                            )
                            .clicked()
                        {
                            match i {
                                0 => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                                1 => {
                                    self.maximized = !self.maximized;
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(
                                        self.maximized,
                                    ));
                                }
                                _ => {
                                    self.monitor.stop.store(true, Ordering::Relaxed);
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                        }
                    }
                });
            });
    }
    fn background(&self, ctx: &egui::Context, _p: Palette) {
        let r = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::background());
        let alpha = if self.acrylic { 218 } else { 255 };
        let colors = if self.settings.dark {
            [
                rgb_a(9, 11, 14, alpha),
                rgb_a(13, 15, 19, alpha),
                rgb_a(11, 13, 17, alpha),
                rgb_a(9, 11, 14, alpha),
            ]
        } else {
            [
                rgb_a(222, 231, 241, alpha),
                rgb_a(241, 237, 232, alpha),
                rgb_a(224, 232, 239, alpha),
                rgb_a(217, 229, 232, alpha),
            ]
        };
        let mut mesh = egui::Mesh::default();
        for (pos, color) in [
            r.left_top(),
            r.right_top(),
            r.left_bottom(),
            r.right_bottom(),
        ]
        .into_iter()
        .zip(colors)
        {
            mesh.colored_vertex(pos, color);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 3, 2);
        painter.add(mesh);
    }
    fn header(&mut self,ui:&mut egui::Ui,s:&State,p:Palette){
        let (r,_)=ui.allocate_exact_size(vec2(ui.available_width(),78.),Sense::hover());
        text(ui,r.min+vec2(1.,0.),"Домашняя станция",12.,p.muted,false);
        text(ui,r.min+vec2(0.,21.),match self.tab{Tab::Overview=>"Моя энергия",Tab::History=>"История",Tab::Device=>"Станция",Tab::Settings=>"Настройки"},29.,p.ink,true);
        let status=Rect::from_min_size(r.right_top()+vec2(-238.,3.),vec2(238.,29.));
        let label=if s.demo{"Демо · пример данных"}else if s.stale(){"Нет свежих данных"}else if s.cloud_mode{"На связи · сервер"}else{"На связи · домашний Wi-Fi"};
        ui.painter().circle_filled(status.min+vec2(5.,13.),3.,if s.stale(){p.faint}else{p.accent});
        text(ui,status.min+vec2(16.,3.),label,13.,p.muted,false);
        let age=s.last_update.map(|ts|(now()-ts).max(0.) as u64);
        let detail=if s.demo{"Демонстрация, не текущие показания".into()}else{age.map(|a| if a<60{format!("Измерение · {a} с назад")}else if a<3600{format!("Измерение · {} мин назад",a/60)}else{format!("Измерение · {} ч {} мин назад",a/3600,a%3600/60)}).unwrap_or("Ожидаем первое измерение".into())};
        ui.painter().text(r.right_top()+vec2(0.,42.),Align2::RIGHT_TOP,detail,regular(12.),p.faint);
    }

    fn projection(&self, s: &State) -> Option<Projection> {
        if s.cloud_mode && !s.demo {
            return None;
        }
        let fallback = [Sample {
            ts: s.last_update.unwrap_or(0.),
            voltage: s.v("battery_voltage").unwrap_or(0.),
            battery: s.v("battery_average_power").unwrap_or(0.),
            load: s.v("output_power").unwrap_or(0.),
            soc: s.v("battery_percent"),
            ..Default::default()
        }];
        let history = if s.history.is_empty() {
            &fallback[..]
        } else {
            &s.history[..]
        };
        let mut projection = battery::project(
            history,
            &s.marks,
            &self.settings.battery,
            self.settings.cutoff_high,
        )?;
        let learned = crate::forecast::estimate(
            history,
            &s.marks,
            self.settings.cutoff_low,
            self.settings.cutoff_high,
            s.config_values.get("battery_bulk_voltage").copied(),
        );
        if let Some(range) = learned.discharge.filter(|r| r.method.starts_with("По ")) {
            projection.discharge = range;
            projection.label = "По завершённым циклам".into();
        }
        if let Some(range) = learned.charge.filter(|r| r.method.starts_with("По ")) {
            projection.charge = range;
            projection.label = "По завершённым циклам".into();
        }
        Some(projection)
    }
    fn overview(&mut self,ui:&mut egui::Ui,s:&State,p:Palette,available:f32){
        let width=ui.available_width(); let stacked=width<850.; let gap=14.;
        let row_height=if stacked{238.}else{(available*0.50).clamp(230.,330.)};
        let rows=if stacked{row_height*2.+gap}else{row_height};
        let (all,_)=ui.allocate_exact_size(vec2(width,rows),Sense::hover());
        let left=if stacked{width}else{width*0.43-gap/2.};
        let battery=Rect::from_min_size(all.min,vec2(left,row_height));
        let flow=if stacked{Rect::from_min_size(all.min+vec2(0.,row_height+gap),vec2(width,row_height))}else{Rect::from_min_max(pos2(all.left()+left+gap,all.top()),all.max)};
        card(ui,battery,p);card(ui,flow,p);self.battery_card(ui,battery,s,p);self.flow(ui,flow,s,p);
        ui.add_space(4.);
        let (metrics,_)=ui.allocate_exact_size(vec2(width,66.),Sense::hover());card(ui,metrics,p);
        for (i,(name,val)) in [("Выход",value(s.v("output_voltage"),1,"В")),("Частота",value(s.v("output_frequency"),1,"Гц")),("Нагрузка",value(s.v("load_percent"),0,"%")),("Температура",value(s.v("inverter_temperature"),0,"°C"))].into_iter().enumerate(){
            let center=pos2(metrics.left()+width*(i as f32+0.5)/4.,metrics.top());
            ui.painter().text(center+vec2(0.,12.),Align2::CENTER_TOP,name,regular(12.),p.muted);
            ui.painter().text(center+vec2(0.,31.),Align2::CENTER_TOP,val,semi(23.),p.ink);
        }
        ui.add_space(4.);
        self.chart(ui,s,p,(available-rows-66.-26.).max(145.));
    }

    fn battery_card(&self,ui:&mut egui::Ui,r:Rect,s:&State,p:Palette){
        text(ui,r.min+vec2(22.,18.),"Ваш резерв",19.,p.ink,true);
        ui.painter().text(r.right_top()+vec2(-22.,18.),Align2::RIGHT_TOP,value(s.v("battery_voltage"),1,"В"),semi(21.),p.ink);
        let valid=!s.stale()||s.demo;
        let soc=s.v("battery_percent").filter(|v|v.is_finite()&&(0.0..=100.).contains(v));
        let radius=(52.+(r.height()-230.)*0.12).min(65.);
        let center=pos2(r.left()+88.,r.top()+r.height()*0.45+9.);
        ui.painter().circle_stroke(center,radius,Stroke::new(6.,p.stroke));
        if let Some(percent)=soc{
            let points=(0..=120).map(|i|{let a=-std::f32::consts::FRAC_PI_2+std::f32::consts::TAU*percent as f32/100.*i as f32/120.;center+vec2(a.cos(),a.sin())*radius}).collect();
            ui.painter().add(Shape::line(points,Stroke::new(6.,if valid{p.accent}else{p.faint})));
        }
        ui.painter().text(center,Align2::CENTER_CENTER,value(soc,0,"%"),medium(30.),p.ink);
        let x=r.left()+180.;let y=center.y-37.;
        let status=if !valid{"Последнее измерение"}else{s.power_status()};
        let galley=ui.painter().layout(status.into(),medium(15.),if valid{p.accent}else{p.muted},(r.right()-x-18.).max(100.));
        ui.painter().galley(pos2(x,y),galley,p.accent);
        text(ui,pos2(x,y+34.),&value(s.v("battery_average_power"),0,"Вт"),27.,p.ink,true);
        text(ui,pos2(x,y+69.),"Мощность батареи",12.,p.muted,false);
        let divider=r.bottom()-78.;line(ui,r.left()+22.,r.right()-22.,divider,p.stroke);
        let projection=self.projection(s);
        for (i,label) in [if s.grid_supporting_home(){"Работа станции"}else{"Резерв"},"Зарядка батареи"].into_iter().enumerate(){
            let x=r.left()+22.+i as f32*(r.width()-44.)/2.;
            text(ui,pos2(x,divider+12.),label,12.,p.muted,false);
            let estimate=if !valid{"—".into()}else if i==0&&s.grid_supporting_home(){"От сети".into()}else if i==0&&s.low_power_discharge(){"Мало данных".into()}else if i==1&&s.cloud_forecast.as_ref().is_some_and(|f|f.charge_complete){"Заряжена".into()}else if i==1&&s.v("battery_average_power").unwrap_or(0.)<=20.{"Ожидание".into()}else if let Some(f)=&s.cloud_forecast{crate::cloud::forecast_text(if i==0{f.runtime_minutes}else{f.charge_minutes})}else{projection.as_ref().map(|f|battery::compact(if i==0{&f.discharge}else{&f.charge})).unwrap_or("Мало данных".into())};
            text(ui,pos2(x,divider+32.),&estimate,18.,p.ink,true);
        }
        ui.interact(r,ui.id().with("battery_details"),Sense::hover()).on_hover_text("Круг — процент инвертора. Прогноз рассчитывается отдельно по напряжению, мощности и истории. Время приблизительное; подробности и калибровка — в истории и настройках.");
    }

    fn flow(&self,ui:&mut egui::Ui,r:Rect,s:&State,p:Palette){
        text(ui,r.min+vec2(22.,18.),"Потоки энергии",19.,p.ink,true);
        ui.painter().text(r.right_top()+vec2(-22.,22.),Align2::RIGHT_TOP,"Вт",regular(12.),p.muted);
        let top=r.top()+65.;let bottom=r.bottom()-65.;let center=pos2(r.center().x,(top+bottom)/2.+8.);
        let left=pos2(r.left()+70.,center.y);let right=pos2(r.right()-70.,center.y);
        for (a,b) in [(pos2(center.x,top+40.),center-vec2(0.,23.)),(center+vec2(0.,23.),pos2(center.x,bottom-12.)),(left+vec2(42.,0.),center-vec2(27.,0.)),(center+vec2(27.,0.),right-vec2(42.,0.))]{
            let distance=a.distance(b);let direction=(b-a).normalized();let mut offset=0.;
            while offset<distance{ui.painter().line_segment([a+direction*offset,a+direction*(offset+4.).min(distance)],Stroke::new(1.2,p.accent.gamma_multiply(0.25)));offset+=9.;}
        }
        let hub=Rect::from_center_size(center,vec2(42.,42.));
        ui.painter().rect_filled(hub,16.,p.accent.gamma_multiply(0.13));
        ui.painter().rect_stroke(hub,16.,Stroke::new(1.,p.accent.gamma_multiply(0.25)),egui::StrokeKind::Inside);bolt(ui.painter(),center,p.accent,24.);
        for (pos,title,key,icon) in [(left,"Сеть","grid_power","grid"),(right,"Дом","output_power","home")]{
            draw_icon(ui.painter(),pos-vec2(0.,18.),icon,p.accent,22.);
            ui.painter().text(pos+vec2(0.,6.),Align2::CENTER_TOP,title,regular(12.),p.muted);
            ui.painter().text(pos+vec2(0.,25.),Align2::CENTER_TOP,value(s.v(key).map(f64::abs),0,"Вт"),semi(23.),p.ink);
        }
        for (y,title,key,icon) in [(top,"Солнце","pv_power","sun"),(bottom,if s.v("battery_average_power").unwrap_or(0.)>20.{"В батарею"}else{"Из батареи"},"battery_average_power","battery")]{
            draw_icon(ui.painter(),pos2(center.x-43.,y),icon,p.accent,20.);
            text(ui,pos2(center.x-23.,y-9.),title,12.,p.muted,false);
            ui.painter().text(pos2(center.x,y+14.),Align2::CENTER_TOP,value(s.v(key).map(f64::abs),0,"Вт"),semi(23.),p.ink);
        }
        ui.interact(r,ui.id().with("flow_details"),Sense::hover()).on_hover_text(format!("Измеренный небаланс / инвертор и потери: {}. Подробные показатели — во вкладке «Станция».",value(loss_from_state(s),0,"Вт")));
    }

    fn chart(&mut self, ui: &mut egui::Ui, s: &State, p: Palette, height: f32) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        card(ui, r, p);
        text(ui, r.min + vec2(23., 18.), "Мощность", 19., p.ink, true);
        for (i, (name, color)) in [("Дом", p.accent), ("Солнце", p.amber), ("Сеть", p.blue)]
            .into_iter()
            .enumerate()
        {
            let narrow = r.width() < 730.;
            let x = r.left() + if narrow { 25. } else { 175. } + i as f32 * 87.;
            ui.painter().circle_filled(
                pos2(x, r.top() + if narrow { 58. } else { 31. }),
                3.,
                color,
            );
            text(
                ui,
                pos2(x + 9., r.top() + if narrow { 48. } else { 21. }),
                name,
                13.,
                p.muted,
                false,
            );
        }
        for (i, (hours, title)) in [(1., "1 ч"), (6., "6 ч"), (24., "24 ч"), (168., "7 д")]
            .into_iter()
            .enumerate()
        {
            let b = Rect::from_min_size(
                r.right_top() + vec2(-218. + i as f32 * 49., 16.),
                vec2(45., 29.),
            );
            let response = ui.interact(b, ui.id().with(("range", i)), Sense::click());
            if response.clicked() {
                self.hours = hours;
            }
            if self.hours == hours {
                ui.painter().rect_filled(b, 9., p.hover);
            }
            ui.painter().text(
                b.center(),
                Align2::CENTER_CENTER,
                title,
                if self.hours == hours {
                    medium(13.)
                } else {
                    regular(13.)
                },
                p.muted,
            );
        }
        let plot = Rect::from_min_max(
            r.min + vec2(61., if r.width() < 730. { 87. } else { 65. }),
            r.max - vec2(24., 32.),
        );
        let end = now();
        let start = end - self.hours * 3600.;
        let data: Vec<_> = s
            .history
            .iter()
            .filter(|x| {
                x.ts >= start && x.ts <= end && [x.load, x.pv, x.grid].iter().all(|v| v.is_finite())
            })
            .collect();
        let high = data
            .iter()
            .map(|x| x.load.max(x.pv).max(x.grid))
            .fold(100., f64::max);
        let low = data
            .iter()
            .map(|x| x.grid.min(x.load).min(x.pv))
            .fold(0., f64::min);
        let (min, max, step) = crate::diagnostics::nice_axis(low, high);
        let steps = ((max - min) / step).round() as usize;
        for i in 0..=steps {
            let y = plot.bottom() - plot.height() * i as f32 / steps.max(1) as f32;
            ui.painter().line_segment(
                [pos2(plot.left(), y), pos2(plot.right(), y)],
                Stroke::new(1_f32, p.stroke.gamma_multiply(0.45)),
            );
            ui.painter().text(
                pos2(plot.left() - 10., y),
                Align2::RIGHT_CENTER,
                format!("{:.0}", min + step * i as f64),
                regular(12.),
                p.faint,
            );
        }
        for i in 0..=4 {
            let x = plot.left() + plot.width() * i as f32 / 4.;
            ui.painter().text(
                pos2(x, plot.bottom() + 17.),
                Align2::CENTER_CENTER,
                crate::diagnostics::chart_tick((end - start) * (1. - i as f64 / 4.)),
                regular(12.),
                p.faint,
            );
        }
        if data.len() < 2 {
            ui.painter().text(
                plot.center() - vec2(0., 8.),
                Align2::CENTER_CENTER,
                "Здесь появится история измерений",
                medium(16.),
                p.muted,
            );
            ui.painter().text(
                plot.center() + vec2(0., 17.),
                Align2::CENTER_CENTER,
                if s.cloud_mode {
                    "Историю сохраняет VPS, даже когда приложение закрыто"
                } else {
                    "Данные сохраняются, пока программа открыта"
                },
                regular(13.),
                p.faint,
            );
            return;
        }
        let painter = ui.painter().with_clip_rect(plot);
        let x_at = |ts: f64| plot.left() + ((ts - start) / (end - start)) as f32 * plot.width();
        // Missing measurements remain gaps, rather than invented interpolated values.
        for pair in data.windows(2) {
            if pair[1].ts - pair[0].ts > (s.history_resolution_seconds * 2.5).max(30.) {
                let gap = Rect::from_min_max(
                    pos2(x_at(pair[0].ts), plot.top()),
                    pos2(x_at(pair[1].ts), plot.bottom()),
                );
                painter.rect_filled(gap, 0., p.hover.gamma_multiply(0.3));
                if gap.width() > 105. {
                    painter.text(
                        gap.center(),
                        Align2::CENTER_CENTER,
                        "Нет записей",
                        regular(12.),
                        p.faint,
                    );
                }
            }
        }
        for (field, color) in [(0, p.accent), (1, p.amber), (2, p.blue)] {
            let value = |row: &crate::monitor::Sample| match field {
                0 => row.load,
                1 => row.pv,
                _ => row.grid,
            };
            // A zero source remains in the legend, without painting over the other sources.
            if data.iter().all(|r| value(r).abs() < 0.5) {
                continue;
            }
            let mut points = Vec::new();
            let mut prev = None;
            for row in &data {
                if prev
                    .is_some_and(|ts| row.ts - ts > (s.history_resolution_seconds * 2.5).max(30.))
                {
                    if points.len() > 1 {
                        painter.add(Shape::line(
                            std::mem::take(&mut points),
                            Stroke::new(2_f32, color),
                        ));
                    }
                    points.clear();
                }
                points.push(pos2(
                    x_at(row.ts),
                    plot.bottom()
                        - ((value(row) - min) / (max - min).max(1.)) as f32 * plot.height(),
                ));
                prev = Some(row.ts);
            }
            if points.len() > 1 {
                painter.add(Shape::line(points, Stroke::new(2_f32, color)));
            }
        }
    }

    fn battery_history_chart(
        &self,
        ui: &mut egui::Ui,
        s: &State,
        p: Palette,
        field: usize,
        title: &str,
    ) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 220.), Sense::hover());
        card(ui, r, p);
        text(ui, r.min + vec2(23., 16.), title, 16., p.ink, true);
        let plot = Rect::from_min_max(r.min + vec2(65., 52.), r.max - vec2(24., 30.));
        let end = now();
        let start = end - self.hours * 3600.;
        let value = |x: &crate::monitor::Sample| match field {
            0 => Some(x.voltage),
            1 => x.soc,
            _ => Some(x.battery),
        };
        let data: Vec<_> = s
            .history
            .iter()
            .filter(|x| x.ts >= start && x.ts <= end)
            .filter_map(|x| value(x).filter(|v| v.is_finite()).map(|v| (x.ts, v)))
            .collect();
        if data.len() < 2 {
            ui.painter().text(
                plot.center(),
                Align2::CENTER_CENTER,
                "Ожидаем историю с VPS",
                regular(14.),
                p.muted,
            );
            return;
        }
        let lo = data.iter().map(|x| x.1).fold(f64::INFINITY, f64::min);
        let hi = data.iter().map(|x| x.1).fold(f64::NEG_INFINITY, f64::max);
        let (lo, hi) = if field == 1 {
            (0., 100.)
        } else {
            let pad = ((hi - lo) * 0.1).max(if field == 0 { 0.1 } else { 10. });
            (lo - pad, hi + pad)
        };
        for i in 0..=4 {
            let y = plot.bottom() - plot.height() * i as f32 / 4.;
            ui.painter().line_segment(
                [pos2(plot.left(), y), pos2(plot.right(), y)],
                Stroke::new(1_f32, p.stroke.gamma_multiply(0.45)),
            );
            ui.painter().text(
                pos2(plot.left() - 8., y),
                Align2::RIGHT_CENTER,
                format!("{:.1}", lo + (hi - lo) * i as f64 / 4.),
                regular(12.),
                p.faint,
            );
            let x = plot.left() + plot.width() * i as f32 / 4.;
            ui.painter().text(
                pos2(x, plot.bottom() + 15.),
                Align2::CENTER_CENTER,
                crate::diagnostics::chart_tick((end - start) * (1. - i as f64 / 4.)),
                regular(12.),
                p.faint,
            );
        }
        let painter = ui.painter().with_clip_rect(plot);
        let mut points = Vec::new();
        let mut prev = None;
        for (ts, v) in data {
            if prev.is_some_and(|t| ts - t > (s.history_resolution_seconds * 2.5).max(30.)) {
                if points.len() > 1 {
                    painter.add(Shape::line(
                        std::mem::take(&mut points),
                        Stroke::new(2_f32, p.accent),
                    ));
                }
                points.clear();
            }
            points.push(pos2(
                plot.left() + ((ts - start) / (end - start)) as f32 * plot.width(),
                plot.bottom() - ((v - lo) / (hi - lo)) as f32 * plot.height(),
            ));
            prev = Some(ts);
        }
        if points.len() > 1 {
            painter.add(Shape::line(points, Stroke::new(2_f32, p.accent)));
        }
    }
    fn history(&mut self, ui: &mut egui::Ui, s: &State, p: Palette) {
        self.chart(ui, s, p, 360.);
        ui.add_space(12.);
        for (field, title) in [
            (0, "Напряжение батареи · В"),
            (1, "Заряд по данным инвертора · %"),
            (2, "Мощность батареи · Вт (+ заряд / − разряд)"),
        ] {
            self.battery_history_chart(ui, s, p, field, title);
            ui.add_space(12.);
        }
        if !s.history_error.is_empty() {
            ui.label(&s.history_error);
        }
        if let Some(f) = &s.cloud_forecast {
            ui.label(format!(
                "Накоплено измерений: {:.1} ч · подходящих завершённых циклов: {}",
                f.observed_hours, f.matching_cycles
            ));
            ui.label(format!("Основа прогноза: {}", f.method));
        }
        ui.label("До накопления нескольких подходящих завершённых циклов точность низкая. Проверенный полный заряд и реальное окончание разряда отмечаются в настройках. Процент инвертора показан для сравнения и не обучает прогноз.");

        ui.add_space(18.);
        ui.horizontal(|ui| {
            if ui
                .button(egui::RichText::new("Экспорт CSV").font(medium(15.)))
                .clicked()
            {
                let path = self.monitor.directory.join("export.csv");
                self.message = match export_csv(&path, &s.history) {
                    Ok(()) => format!("Сохранено: {}", path.display()),
                    Err(e) => e.to_string(),
                };
            }
            ui.label(
                egui::RichText::new("Хранятся последние 7 дней")
                    .font(regular(14.))
                    .color(p.muted),
            );
        });
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        ui.add_space(20.);
        ui.label(egui::RichText::new("Диапазон оставшегося времени учитывает историю мощности батареи. Пропуски не заполняются.").font(regular(14.)).color(p.muted));
    }
    fn device(&mut self, ui: &mut egui::Ui, s: &State, p: Palette) {
        ui.horizontal(|ui| {
            for (i, title) in ["Показатели", "Параметры", "Регистры"]
                .into_iter()
                .enumerate()
            {
                if ui
                    .selectable_label(
                        self.device_tab == i,
                        egui::RichText::new(title).font(medium(15.)),
                    )
                    .clicked()
                {
                    self.device_tab = i;
                }
            }
        });
        ui.add_space(17.);
        egui::Frame::NONE
            .fill(p.card)
            .corner_radius(20)
            .stroke(Stroke::new(1_f32, p.stroke))
            .inner_margin(23)
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new("ANJ-4000W-24V-WIFI")
                        .font(semi(22.))
                        .color(p.ink),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "{} · Protocol {} · только чтение",
                        self.settings.ip,
                        s.protocol.map(|v| v.to_string()).unwrap_or("—".into())
                    ))
                    .font(regular(14.))
                    .color(p.muted),
                );
                ui.add_space(22.);
                egui::Grid::new("all_metrics")
                    .num_columns(2)
                    .spacing([35., 15.])
                    .min_col_width((ui.available_width() * 0.52).max(200.))
                    .striped(true)
                    .show(ui, |ui| {
                        if self.device_tab == 2 {
                            for (address, raw) in &s.raw {
                                ui.label(
                                    egui::RichText::new(format!("Регистр {address}"))
                                        .font(regular(15.))
                                        .color(p.muted),
                                );
                                ui.label(
                                    egui::RichText::new(raw.to_string())
                                        .font(medium(17.))
                                        .color(p.ink),
                                );
                                ui.end_row();
                            }
                        } else {
                            let schema: serde_json::Value = serde_json::from_str(SCHEMA).unwrap();
                            let section = if self.device_tab == 0 {
                                "live"
                            } else {
                                "config"
                            };
                            let values = if self.device_tab == 0 {
                                &s.values
                            } else {
                                &s.config_values
                            };
                            for spec in schema[section].as_array().unwrap() {
                                let key = spec["key"].as_str().unwrap();
                                let (title, unit) = metric_label(key);
                                let result = if key == "operating_mode" {
                                    mode(values.get(key).copied()).into()
                                } else {
                                    let map = spec
                                        .get("enum_map")
                                        .filter(|v| !v.is_null())
                                        .or_else(|| {
                                            spec["enum_table"]
                                                .as_str()
                                                .and_then(|n| schema["enums"].get(n))
                                        });
                                    if let (Some(map), Some(v)) = (map, values.get(key)) {
                                        map.get(format!("{}", *v as i64))
                                            .and_then(|v| v.as_str())
                                            .map(translate_enum)
                                            .unwrap_or(format!("Код {v}"))
                                    } else {
                                        value(values.get(key).copied(), 2, unit)
                                    }
                                };
                                ui.label(
                                    egui::RichText::new(title).font(regular(15.)).color(p.muted),
                                );
                                ui.label(
                                    egui::RichText::new(result).font(medium(17.)).color(p.ink),
                                );
                                ui.end_row();
                            }
                            if self.device_tab == 0 {
                                for (key, title) in [
                                    ("fault_code", "Код ошибки"),
                                    ("warning_code", "Предупреждения"),
                                ] {
                                    ui.label(
                                        egui::RichText::new(title)
                                            .font(regular(15.))
                                            .color(p.muted),
                                    );
                                    ui.label(
                                        egui::RichText::new(if key == "warning_code" {
                                            s.faults
                                                .get(key)
                                                .map(|v| {
                                                    if *v == 0. {
                                                        "Нет".into()
                                                    } else {
                                                        crate::diagnostics::warnings(*v as u32)
                                                            .join("; ")
                                                    }
                                                })
                                                .unwrap_or_else(|| "—".into())
                                        } else {
                                            value(s.faults.get(key).copied(), 0, "")
                                        })
                                        .font(medium(17.))
                                        .color(p.ink),
                                    );
                                    ui.end_row();
                                }
                            }
                        }
                    });
            });
    }
    fn activate_server(&mut self, config: crate::cloud::CloudConfig, name: &str) {
        crate::cloud::remember(&mut self.settings.connection_history, &config, name);
        self.settings.server_mode = true;
        self.settings.cloud = Some(config);
        self.message = match self.monitor.reconfigure(&self.settings) {
            Ok(()) => "Сервер сохранён. Получаем показания…".into(),
            Err(error) => error.to_string(),
        };
        self.cloud_code.clear();
    }
    fn connection_settings(&mut self, ui: &mut egui::Ui, p: Palette) {
        ui.label(egui::RichText::new("Подключение к серверу").font(semi(21.)));
        ui.label(
            egui::RichText::new(
                "Логгер остаётся подключённым к VPS. Код достаточно ввести один раз.",
            )
            .font(regular(13.))
            .color(p.muted),
        );
        let mut selected = None;
        let mut deleted = None;
        for index in 0..self.settings.connection_history.len() {
            let profile = self.settings.connection_history[index].clone();
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(
                            &mut self.settings.connection_history[index].name,
                        )
                        .char_limit(64)
                        .desired_width(195.),
                    )
                    .changed()
                {
                    let _ = self.monitor.save_config(&self.settings);
                }
                if ui.button("Подключить").clicked() {
                    selected = Some((
                        profile.config.clone(),
                        self.settings.connection_history[index].name.clone(),
                    ));
                }
                if ui.small_button("Удалить").clicked() {
                    deleted = Some(index);
                }
            });
            ui.label(
                egui::RichText::new(
                    reqwest::Url::parse(&profile.config.url)
                        .ok()
                        .and_then(|u| u.host_str().map(str::to_owned))
                        .unwrap_or_default(),
                )
                .font(regular(12.))
                .color(p.faint),
            );
        }
        if let Some(index) = deleted {
            let deleted = self.settings.connection_history.remove(index);
            if self
                .settings
                .cloud
                .as_ref()
                .is_some_and(|c| c.url == deleted.config.url)
            {
                self.settings.cloud = None;
                self.settings.server_mode = true;
                let _ = self.monitor.reconfigure(&self.settings);
            } else {
                let _ = self.monitor.save_config(&self.settings);
            }
            self.message = "Подключение удалено".into();
        } else if let Some((config, name)) = selected {
            self.activate_server(config, &name);
        }
        ui.add_space(8.);
        ui.label("Новое подключение");
        ui.add(
            egui::TextEdit::singleline(&mut self.cloud_name)
                .char_limit(64)
                .desired_width(ui.available_width())
                .hint_text("Название сервера"),
        );
        ui.add(
            egui::TextEdit::singleline(&mut self.cloud_code)
                .password(true)
                .desired_width(ui.available_width())
                .hint_text("Код GLASS1 из установщика VPS"),
        );
        if ui.button("Сохранить и подключить сервер").clicked() {
            match crate::cloud::CloudConfig::parse(&self.cloud_code) {
                Ok(config) => {
                    let name = self.cloud_name.clone();
                    self.activate_server(config, &name);
                }
                Err(error) => self.message = error.to_string(),
            }
        }
    }
    fn settings_page(&mut self, ui:&mut egui::Ui, s:&State, p:Palette) {
        egui::Frame::NONE.fill(p.card).corner_radius(24).stroke(Stroke::new(1.,p.stroke)).inner_margin(24).show(ui,|ui|{
  self.connection_settings(ui, p);ui.add_space(18.);
  ui.label(egui::RichText::new("Батарея").font(semi(21.)));ui.label("2 × LiFePO₄ 12,8 В · последовательное соединение");ui.add_space(8.);ui.horizontal(|ui|{ui.label("Ёмкость комплекта");ui.add_enabled(!s.cloud_mode,egui::DragValue::new(&mut self.settings.battery.capacity_ah).range(10.0..=2000.0).speed(5.).suffix(" А·ч"));});ui.horizontal(|ui|{ui.label("Сценарий зарядки");ui.add_enabled(!s.cloud_mode,egui::DragValue::new(&mut self.settings.battery.charge_a).range(1.0..=150.0).speed(1.).suffix(" А"));});ui.label(egui::RichText::new(if s.cloud_mode {"В серверном режиме профиль батареи и прогноз задаёт VPS."} else {"Ток здесь используется только в прогнозе. Зарядку инвертора программа не меняет."}).font(regular(13.)).color(p.muted));ui.add_space(18.);
  ui.label(egui::RichText::new("Внешний вид").font(semi(21.)));ui.add(egui::Slider::new(&mut self.settings.scale,0.85..=1.5).text("Масштаб"));if !self.settings.dark {ui.add(egui::Slider::new(&mut self.settings.opacity,0.18..=0.85).text("Плотность стекла"));}ui.checkbox(&mut self.settings.dark,"Тёмная тема");ui.add_space(18.);
  egui::CollapsingHeader::new("Прямое домашнее подключение").show(ui,|ui|{ui.label("IP инвертора");ui.text_edit_singleline(&mut self.ip_edit);ui.label("Номер модуля");ui.text_edit_singleline(&mut self.pn_edit);ui.label(egui::RichText::new("Этот режим переключит логгер с VPS на ПК.").font(regular(13.)).color(p.muted));if ui.button("Подключить напрямую вместо сервера").clicked(){if self.ip_edit.parse::<std::net::Ipv4Addr>().is_ok()&&!self.pn_edit.is_empty(){self.settings.server_mode=false;self.settings.ip=self.ip_edit.clone();self.settings.pn=self.pn_edit.clone();self.message=match self.monitor.reconfigure(&self.settings){Ok(())=>"Прямое подключение включено".into(),Err(e)=>e.to_string()};}}});
  egui::CollapsingHeader::new("Уточнение расчёта времени").show(ui,|ui|{
   ui.label("Стартовая модель использует типовую кривую LiFePO₄, номинальную ёмкость и широкий диапазон неопределённости. Более точный отсчёт начинается от проверенного полного/пустого состояния и измеренных Вт·ч.");
   ui.horizontal(|ui|{ui.label("Порог отключения");ui.add_enabled(!s.cloud_mode,egui::DragValue::new(&mut self.settings.cutoff_low).range(20.0..=25.0).speed(0.1).suffix(" В"));ui.label("—");ui.add_enabled(!s.cloud_mode,egui::DragValue::new(&mut self.settings.cutoff_high).range(20.0..=25.0).speed(0.1).suffix(" В"));});if self.settings.cutoff_high<self.settings.cutoff_low{self.settings.cutoff_high=self.settings.cutoff_low;}
   ui.checkbox(&mut self.confirm_full,"Батарея действительно полностью заряжена");if ui.add_enabled(self.confirm_full&&!s.demo,egui::Button::new("Запомнить полный заряд")).clicked(){self.message=match self.monitor.mark_terminal("full"){Ok(())=>{self.confirm_full=false;if s.cloud_mode {"Запрос отметки отправлен на VPS.".into()} else {"Полный заряд сохранён для учёта энергии.".into()}},Err(e)=>e.to_string()};}
   ui.checkbox(&mut self.confirm_empty,"Только что было отключение из-за разряда");if ui.add_enabled(self.confirm_empty&&!s.demo,egui::Button::new("Запомнить окончание разряда")).clicked(){self.message=match self.monitor.mark_terminal("empty"){Ok(())=>{self.confirm_empty=false;if s.cloud_mode {"Запрос отметки отправлен на VPS.".into()} else {"Окончание разряда сохранено.".into()}},Err(e)=>e.to_string()};}
   if s.cloud_mode && ui.button("Отменить последнюю серверную отметку").clicked(){let _=self.monitor.mark_terminal("undo");} ui.label(&s.error);
   ui.label(format!("Отмеченных завершений: {}. Не ориентируйтесь только на проценты инвертора при отметке полного заряда.",s.marks.len()));
  });ui.add_space(18.);if ui.add_sized([ui.available_width(),40.],egui::Button::new(egui::RichText::new("Сохранить").font(semi(16.)).color(rgb(25,16,12))).fill(p.accent).corner_radius(8)).clicked(){if self.settings.server_mode || (self.ip_edit.parse::<std::net::Ipv4Addr>().is_ok()&&!self.pn_edit.is_empty()){let changed=!self.settings.server_mode && (self.settings.ip!=self.ip_edit||self.settings.pn!=self.pn_edit);if self.ip_edit.parse::<std::net::Ipv4Addr>().is_ok(){self.settings.ip=self.ip_edit.clone();self.settings.pn=self.pn_edit.clone();}self.message=match self.monitor.save_config(&self.settings){Ok(())=>{ui.ctx().set_zoom_factor(self.settings.scale);if changed{"Сохранено. Перезапустите для нового адреса.".into()}else{"Сохранено".into()}},Err(e)=>e.to_string()};}else{self.message="Проверьте IP и номер модуля".into();}}
  if !self.message.is_empty(){ui.label(egui::RichText::new(&self.message).font(regular(14.)).color(p.accent));}
        });
    }

}

pub fn setup_style(ctx: &egui::Context, config: &Config) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, data) in [
        (
            "Inter",
            include_bytes!("../assets/Inter-Regular.ttf").as_slice(),
        ),
        (
            "InterMedium",
            include_bytes!("../assets/Inter-Medium.ttf").as_slice(),
        ),
        (
            "InterSemi",
            include_bytes!("../assets/Inter-SemiBold.ttf").as_slice(),
        ),
    ] {
        fonts.font_data.insert(
            name.into(),
            Arc::new(egui::FontData::from_owned(data.to_vec())),
        );
        let mut family = vec![name.into()];
        family.extend(fonts.families[&FontFamily::Proportional].clone());
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    fonts
        .families
        .get_mut(&FontFamily::Proportional)
        .unwrap()
        .insert(0, "Inter".into());
    ctx.set_fonts(fonts);
    let mut style = (*ctx.style()).clone();
    style
        .text_styles
        .insert(egui::TextStyle::Body, regular(15.));
    style
        .text_styles
        .insert(egui::TextStyle::Button, medium(15.));
    style
        .text_styles
        .insert(egui::TextStyle::Small, regular(13.));
    style
        .text_styles
        .insert(egui::TextStyle::Heading, semi(23.));
    style.spacing.item_spacing = vec2(10., 9.);
    style.visuals = theme_visuals(config.dark);
    ctx.set_style(style);
    ctx.set_zoom_factor(config.scale);
}
fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Inter".into()))
}
fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("InterMedium".into()))
}
fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("InterSemi".into()))
}
fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}
fn rgb_a(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}
fn text(ui: &egui::Ui, pos: Pos2, label: &str, size: f32, color: Color32, strong: bool) {
    ui.painter().text(
        pos,
        Align2::LEFT_TOP,
        label,
        if strong { semi(size) } else { regular(size) },
        color,
    );
}
fn line(ui: &egui::Ui, left: f32, right: f32, y: f32, color: Color32) {
    ui.painter()
        .line_segment([pos2(left, y), pos2(right, y)], Stroke::new(1_f32, color));
}
fn menu_item(
    ui: &mut egui::Ui,
    label: &str,
    icon: &str,
    selected: bool,
    p: Palette,
) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 43.), Sense::click());
    if selected || response.hovered() {
        ui.painter().rect_filled(
            r,
            8.,
            if selected {
                p.accent.gamma_multiply(0.13)
            } else {
                p.hover
            },
        );
    }
    draw_icon(
        ui.painter(),
        r.left_center() + vec2(19., 0.),
        icon,
        if selected { p.accent } else { p.muted },
        17.,
    );
    ui.painter().text(
        r.left_center() + vec2(39., 0.),
        Align2::LEFT_CENTER,
        label,
        if selected { medium(15.) } else { regular(15.) },
        if selected { p.ink } else { p.muted },
    );
    if selected {
        ui.painter()
            .circle_filled(r.right_center() - vec2(12., 0.), 2.5, p.accent);
    }
    response
}
fn card(ui: &egui::Ui, r: Rect, p: Palette) {
    let dark = p.ink.r() > 200;
    ui.painter().rect_filled(
        r.translate(vec2(0., 3.)),
        24.,
        Color32::from_black_alpha(20),
    );
    if dark {
        gradient_box(ui.painter(), r, 24., rgb(25, 26, 29), rgb(18, 19, 22));
    } else {
        ui.painter().rect_filled(r, 24., p.card);
    }
    ui.painter().rect_stroke(
        r,
        24.,
        Stroke::new(1_f32, p.stroke),
        egui::StrokeKind::Inside,
    );
}
/// Rounded native mesh with a restrained vertical surface gradient.
fn gradient_box(p: &egui::Painter, r: Rect, radius: f32, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    let color = |y: f32| {
        let t = ((y - r.top()) / r.height().max(1.)).clamp(0., 1.);
        Color32::from_rgba_premultiplied(
            (top.r() as f32 * (1. - t) + bottom.r() as f32 * t) as u8,
            (top.g() as f32 * (1. - t) + bottom.g() as f32 * t) as u8,
            (top.b() as f32 * (1. - t) + bottom.b() as f32 * t) as u8,
            (top.a() as f32 * (1. - t) + bottom.a() as f32 * t) as u8,
        )
    };
    mesh.colored_vertex(r.center(), color(r.center().y));
    for (center, angle) in [
        (r.right_top() + vec2(-radius, radius), -90.),
        (r.right_bottom() + vec2(-radius, -radius), 0.),
        (r.left_bottom() + vec2(radius, -radius), 90.),
        (r.left_top() + vec2(radius, radius), 180.),
    ] {
        for i in 0..=8 {
            let a = (angle + i as f32 * 90. / 8.).to_radians();
            let point = center + vec2(a.cos(), a.sin()) * radius;
            mesh.colored_vertex(point, color(point.y));
        }
    }
    let count = mesh.vertices.len() as u32 - 1;
    for i in 1..=count {
        mesh.add_triangle(0, i, if i == count { 1 } else { i + 1 });
    }
    p.add(mesh);
}
fn theme_visuals(dark: bool) -> egui::Visuals {
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let orange = if dark {
        rgb(249, 113, 63)
    } else {
        rgb(191, 74, 32)
    };
    v.selection.bg_fill = orange.gamma_multiply(0.28);
    v.selection.stroke = Stroke::new(1_f32, orange);
    v.hyperlink_color = orange;
    v.widgets.active.bg_fill = orange.gamma_multiply(0.24);
    v.widgets.active.fg_stroke = Stroke::new(1.5_f32, orange);
    v.widgets.hovered.bg_stroke = Stroke::new(1_f32, orange.gamma_multiply(0.55));
    for widget in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
        &mut v.widgets.noninteractive,
    ] {
        widget.corner_radius = 8.into();
    }
    if dark {
        v.window_fill = rgb(22, 23, 26);
        v.panel_fill = rgb(13, 15, 19);
        v.extreme_bg_color = rgb(13, 14, 17);
        v.widgets.inactive.bg_fill = rgb(33, 34, 38);
        v.widgets.inactive.weak_bg_fill = rgb(33, 34, 38);
        v.widgets.hovered.bg_fill = rgb(43, 42, 42);
    }
    v
}
fn banner(ui: &mut egui::Ui, message: &str, p: Palette) {
    egui::Frame::NONE
        .fill(p.amber.gamma_multiply(0.14))
        .corner_radius(12)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.label(egui::RichText::new(message).font(regular(14.)).color(p.ink));
        });
    ui.add_space(12.);
}
pub fn value(value: Option<f64>, precision: usize, unit: &str) -> String {
    value
        .filter(|x| x.is_finite())
        .map(|x| format!("{x:.precision$} {unit}").replace('.', ","))
        .unwrap_or_else(|| format!("— {unit}"))
}
fn bolt(p: &egui::Painter, c: Pos2, color: Color32, size: f32) {
    let s = size / 2.;
    p.add(Shape::line(
        vec![
            c + vec2(0.3 * s, -s),
            c + vec2(-0.7 * s, 0.15 * s),
            c + vec2(-0.05 * s, 0.15 * s),
            c + vec2(-0.3 * s, s),
            c + vec2(0.75 * s, -0.2 * s),
            c + vec2(0.05 * s, -0.2 * s),
            c + vec2(0.3 * s, -s),
        ],
        Stroke::new(1.8_f32, color),
    ));
}
fn draw_icon(p: &egui::Painter, c: Pos2, name: &str, color: Color32, size: f32) {
    let s = size / 2.;
    let stroke = Stroke::new(1.5_f32, color);
    match name {
        "settings" => {
            p.circle_stroke(c, s * 0.67, stroke);
            p.circle_stroke(c, s * 0.24, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * s * 0.67, c + d * s], stroke);
            }
        }
        "sun" => {
            p.circle_stroke(c, s * 0.45, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * s * 0.72, c + d * s], stroke);
            }
        }
        "home" => {
            p.add(Shape::line(
                vec![c + vec2(-s, 0.), c + vec2(0., -s), c + vec2(s, 0.)],
                stroke,
            ));
            p.add(Shape::line(
                vec![
                    c + vec2(-s * 0.7, -s * 0.2),
                    c + vec2(-s * 0.7, s),
                    c + vec2(s * 0.7, s),
                    c + vec2(s * 0.7, -s * 0.2),
                ],
                stroke,
            ));
        }
        "battery" => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(size, size * 0.58)),
                3.,
                stroke,
                egui::StrokeKind::Inside,
            );
            p.line_segment(
                [c + vec2(s + 2., -s * 0.2), c + vec2(s + 2., s * 0.2)],
                stroke,
            );
            for i in -1..=1 {
                p.line_segment(
                    [
                        c + vec2(i as f32 * s * 0.45, -s * 0.25),
                        c + vec2(i as f32 * s * 0.45, s * 0.25),
                    ],
                    stroke,
                );
            }
        }
        "grid" => {
            p.add(Shape::line(
                vec![
                    c + vec2(-s * 0.7, s),
                    c + vec2(0., -s),
                    c + vec2(s * 0.7, s),
                ],
                stroke,
            ));
            for i in 0..3 {
                let y = -s * 0.4 + i as f32 * s * 0.6;
                p.line_segment([c + vec2(-s * 0.8, y), c + vec2(s * 0.8, y)], stroke);
            }
        }
        "chart" | "wave" => {
            p.add(Shape::line(
                vec![
                    c + vec2(-s, s * 0.6),
                    c + vec2(-s * 0.3, -s * 0.3),
                    c + vec2(s * 0.25, s * 0.2),
                    c + vec2(s, -s * 0.7),
                ],
                stroke,
            ));
        }
        _ => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(size * 0.8, size * 0.8)),
                4.,
                stroke,
                egui::StrokeKind::Inside,
            );
            p.rect_stroke(
                Rect::from_center_size(c, vec2(size * 0.35, size * 0.35)),
                1.,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
    }
}
fn translate_enum(s: &str) -> String {
    match s {
        "Single" => "Одиночный",
        "Parallel" => "Параллельный",
        "Enabled" | "Enable" => "Включено",
        "Disabled" | "Disable" => "Выключено",
        "Manual" => "Вручную",
        "Auto" => "Авто",
        "Utility First (UTI)" => "Сначала сеть (UTI)",
        "Solar First (SOL)" => "Сначала солнце (SOL)",
        "Solar-Battery-Utility (SBU)" => "Солнце → батарея → сеть",
        "Solar-Utility-Battery (SUB)" => "Солнце → сеть → батарея",
        "Beeps Off" => "Выключен",
        "Beeps On" => "Включён",
        "Appliances" => "Бытовые приборы",
        "Generator" => "Генератор",
        other => other,
    }
    .into()
}
fn export_csv(path: &std::path::Path, samples: &[Sample]) -> std::io::Result<()> {
    let mut file = fs::File::create(path)?;
    writeln!(
        file,
        "ts,load_w,pv_w,grid_w,battery_w,voltage_v,soc_reported"
    )?;
    for s in samples {
        writeln!(
            file,
            "{},{},{},{},{},{},{}",
            s.ts,
            s.load,
            s.pv,
            s.grid,
            s.battery,
            s.voltage,
            s.soc.map(|v| v.to_string()).unwrap_or_default()
        )?;
    }
    Ok(())
}
pub fn metric_label(key: &str) -> (&str, &str) {
    match key {
        "operating_mode" => ("Режим работы", ""),
        "grid_voltage" => ("Напряжение сети", "В"),
        "grid_frequency" => ("Частота сети", "Гц"),
        "grid_power" => ("Мощность сети", "Вт"),
        "inverter_voltage" => ("Напряжение инвертора", "В"),
        "inverter_current" => ("Ток инвертора", "А"),
        "inverter_frequency" => ("Частота инвертора", "Гц"),
        "inverter_power" => ("Мощность инвертора", "Вт"),
        "inverter_charging_power" => ("Мощность зарядки инвертора", "Вт"),
        "output_voltage" => ("Выходное напряжение", "В"),
        "output_current" => ("Выходной ток", "А"),
        "output_frequency" => ("Выходная частота", "Гц"),
        "output_power" => ("Активная мощность нагрузки", "Вт"),
        "output_va" => ("Полная мощность нагрузки", "ВА"),
        "battery_voltage" => ("Напряжение батареи", "В"),
        "battery_average_current" => ("Средний ток батареи", "А"),
        "battery_average_power" => ("Средняя мощность батареи", "Вт"),
        "pv_voltage" => ("Напряжение панелей", "В"),
        "pv_current" => ("Ток панелей", "А"),
        "pv_power" => ("Солнечная генерация", "Вт"),
        "pv_charging_power" => ("Зарядка от солнца", "Вт"),
        "load_percent" => ("Загрузка инвертора", "%"),
        "dcdc_temperature" => ("Температура DC/DC", "°C"),
        "inverter_temperature" => ("Температура инвертора", "°C"),
        "battery_percent" => ("Заряд, сообщаемый инвертором", "%"),
        "power_flow_status" => ("Битовая маска потоков", ""),
        "battery_current" => ("Ток батареи", "А"),
        "charge_average_current" => ("Средний ток зарядки", "А"),
        "pv_charging_current" => ("Ток зарядки от солнца", "А"),
        "output_mode" => ("Режим выхода", ""),
        "output_source_priority" => ("Приоритет питания", ""),
        "input_voltage_range" => ("Диапазон входного напряжения", ""),
        "buzzer_mode" => ("Звуковой сигнал", ""),
        "lcd_backlight_mode" => ("Подсветка дисплея", ""),
        "lcd_auto_return_mode" => ("Возврат экрана", ""),
        "power_saving_mode" => ("Энергосбережение", ""),
        "overload_restart_mode" => ("Перезапуск при перегрузке", ""),
        "over_temperature_restart_mode" => ("Перезапуск при перегреве", ""),
        "overload_bypass_mode" => ("Байпас при перегрузке", ""),
        "battery_equalization_mode" => ("Выравнивание батареи", ""),
        "warning_mask_i" => ("Маска предупреждений", ""),
        "output_rating_voltage" => ("Номинальное напряжение", "В"),
        "output_rating_frequency" => ("Номинальная частота", "Гц"),
        "battery_type" => ("Тип батареи", ""),
        "battery_overvoltage_protection_voltage" => ("Защита от перенапряжения", "В"),
        "battery_bulk_voltage" => ("Основное напряжение заряда", "В"),
        "battery_float_voltage" => ("Поддерживающее напряжение", "В"),
        "battery_redischarge_voltage" => ("Возврат к разряду батареи", "В"),
        "battery_under_voltage" => ("Порог при наличии сети", "В"),
        "battery_under_voltage_off_grid" => ("Порог в автономном режиме", "В"),
        "charge_source_priority" => ("Приоритет зарядки", ""),
        "max_charge_current" => ("Максимальный ток зарядки", "А"),
        "max_ac_charge_current" => ("Максимальный ток от сети", "А"),
        "battery_equalization_voltage" => ("Напряжение выравнивания", "В"),
        "battery_equalization_time" => ("Время выравнивания", "мин"),
        "battery_equalization_timeout" => ("Тайм-аут выравнивания", "мин"),
        "battery_equalization_interval" => ("Интервал выравнивания", "дн"),
        "automatic_mains_output_enabled" => ("Автоматический выход сети", ""),
        _ => (key, ""),
    }
}

fn loss_from_state(s: &State) -> Option<f64> {
    if !s.history.is_empty() {
        return crate::diagnostics::inverter_and_losses(&s.history);
    }
    let row = Sample {
        ts: s.last_update?,
        grid: s.v("grid_power")?,
        pv: s.v("pv_power")?,
        battery: s.v("battery_average_power")?,
        load: s.v("output_power")?,
        ..Default::default()
    };
    crate::diagnostics::inverter_and_losses(&[row])
}
