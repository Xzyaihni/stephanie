use std::{
    f32,
    str::FromStr,
    net::SocketAddr,
    fs::{self, ReadDir},
    borrow::Cow,
    path::PathBuf,
    rc::Rc,
    collections::HashMap
};

use nalgebra::{vector, Vector2, Matrix4};

use strum::IntoEnumIterator;

use vulkano::buffer::BufferContents;

use yanyaengine::{
    game_object::*,
    KeyCode,
    FontsContainer,
    Control,
    SolidObject,
    camera::Camera
};

use crate::{
    VERSION,
    settings::*,
    app::ProgramShaders,
    client::{
        self,
        ui_common::*,
        SlicedTexture,
        game_state::{
            KeyMapping,
            UiControls,
            ControlsController,
            Control as GameControl
        }
    },
    common::{
        clamped_lerp,
        with_error,
        sanitized_name,
        from_upper_camel,
        world_path,
        world_save_path,
        player_save_path,
        some_or_return,
        some_or_value,
        render_info::*,
        palettes::Palette,
        ColorPalette,
        Stateful,
        EntityInfo,
        world::WorldSave,
        chunk_saver::{load_world_file, json_loader},
        colors::Lcha,
        lazy_transform::SpringScalingInfo
    }
};


#[repr(C)]
#[derive(BufferContents)]
pub struct BackgroundInfo
{
    animation: f32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum MainMenuId
{
    Screen,
    Padding(u32),
    MenuScreen,
    Menu,
    RightMenu,
    VerticalMenu,
    Version,
    Main(MainPartId),
    Options(OptionsPartId),
    OptionsExtras(OptionsPartId),
    Controls(ControlsPartId),
    WorldSelect(WorldSelectPartId),
    WorldCreate(WorldCreatePartId),
    AddressEnter(AddressEnterPartId)
}

impl Idable for MainMenuId
{
    fn screen() -> Self
    {
        Self::Screen
    }

    fn padding(id: u32) -> Self
    {
        Self::Padding(id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum MainPartId
{
    Title(AlignPartId),
    Buttons(AlignPartId),
    Start(ButtonPartId),
    Options(ButtonPartId),
    Quit(ButtonPartId)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum AlignPartId
{
    Outer,
    Inner
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum OptionsPartId
{
    Menu,
    Controls(ButtonPartId),
    Extras(ButtonPartId),
    FrameLimitToggle(ButtonPartId),
    OnlineModeToggle(ButtonPartId),
    DebugToggle(ButtonPartId),
    Back(ButtonPartId)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ControlsPartId
{
    PanelOuter,
    PanelBetween,
    Title,
    TitleText,
    Separator(SeparatorPartId),
    Panel,
    Buttons,
    Back(ButtonPartId),
    List(UiListPart),
    Button(GameControl, ControlButtonPartId)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ControlButtonPartId
{
    Body,
    Text,
    Binding
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SeparatorPartId
{
    Outer,
    Body
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum WorldSelectPartId
{
    PanelOuter,
    Panel,
    List(UiListPart),
    Button(usize, WorldButtonPartId),
    Buttons,
    Create(ButtonPartId),
    Back(ButtonPartId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum WorldCreatePartId
{
    Panel,
    PanelInner,
    Message,
    Textbox(TextboxPartId),
    MessageColor,
    ColorsPanel,
    ColorsPanelRow(usize),
    ColorsPanelColor(usize),
    ColorsPanelColorHover(usize, u32),
    Buttons,
    Confirm(ButtonPartId),
    Back(ButtonPartId)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum AddressEnterPartId
{
    Panel,
    PanelInner,
    Message,
    Textbox(TextboxPartId),
    Buttons,
    Confirm(ButtonPartId),
    Back(ButtonPartId)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum WorldButtonPartId
{
    Body,
    Text
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ButtonPartId
{
    PanelOuter,
    Panel,
    Body,
    Text,
    BarOuter,
    Bar,
    BarText,
    TextValue,
    TooltipPanel,
    TooltipPanelInner,
    Tooltip
}

pub enum MenuAction
{
    None,
    Rebind(GameControl, KeyMapping),
    SetFrameLimit(FrameLimit),
    Quit,
    Start
}

#[derive(Clone, Copy)]
enum MenuState
{
    Main,
    Options,
    OptionsExtras,
    Controls,
    WorldSelect,
    WorldCreate,
    AddressEnter
}

const BUTTON_SIZE: f32 = 0.05;

#[derive(Clone)]
pub struct NameInfo
{
    info: TextboxInfo,
    last_text: Option<String>,
    duplicate: bool
}

impl NameInfo
{
    pub fn new(info: TextboxInfo) -> Self
    {
        Self{info, last_text: None, duplicate: false}
    }

    fn recalculate_allowed(&mut self, worlds: &[String])
    {
        self.last_text = Some(self.info.text.clone());

        let world_name = self.world_name();
        self.duplicate = worlds.contains(&world_name);
    }

    pub fn is_allowed(&self) -> bool
    {
        !self.info.text.is_empty() && !self.duplicate
    }

    pub fn display_name(self) -> String
    {
        self.info.text
    }

    pub fn world_name(&self) -> String
    {
        sanitized_name(&self.info.text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnlineMode
{
    Off,
    Host,
    Client
}

impl OnlineMode
{
    fn as_str(&self) -> &str
    {
        match self
        {
            Self::Off => "off",
            Self::Host => "host",
            Self::Client => "client"
        }
    }

    fn next(self) -> Self
    {
        match self
        {
            Self::Off => Self::Host,
            Self::Host => Self::Client,
            Self::Client => Self::Off
        }
    }
}

#[derive(Clone)]
pub struct MenuClientInfo
{
    pub address: TextboxInfo,
    pub name: NameInfo,
    pub palette: ColorPalette,
    pub online_mode: OnlineMode,
    pub debug: bool
}

pub struct WorldInfo
{
    display_name: String,
    id: usize
}

#[derive(Clone)]
struct ButtonInfo
{
    name: String,
    width: UiElementSize<MainMenuId>,
    height: UiElementSize<MainMenuId>,
    body_width: UiElementSize<MainMenuId>,
    override_font_size: Option<u32>,
    padding_left: UiElementSize<MainMenuId>,
    padding_right: UiElementSize<MainMenuId>,
    align_left: bool,
    disabled: bool,
    invert_colors: bool
}

struct Binding
{
    pub control: GameControl,
    pub mapping: Option<KeyMapping>,
    pub duplicate: bool
}

struct UiInfo<'a, 'b, 'c, 'd, 'e, 'f, 'g>
{
    controls: &'b mut UiControls<MainMenuId>,
    bindings: &'e mut UiList<Binding>,
    settings_config: &'g mut Stateful<GameSettings>,
    sliced_textures: &'a HashMap<String, SlicedTexture>,
    palettes: &'a [Palette],
    fonts: &'a FontsContainer,
    info: &'c mut MenuClientInfo,
    world_check_names: &'a Vec<String>,
    worlds: &'d mut UiList<WorldInfo>,
    controls_taken: &'f mut Option<GameControl>,
    state: MenuState,
    dt: f32
}

pub struct MainMenu
{
    pub info: MenuClientInfo,
    shaders: ProgramShaders,
    sliced_textures: Rc<HashMap<String, SlicedTexture>>,
    palettes: Vec<Palette>,
    fonts: Rc<FontsContainer>,
    screen_object: SolidObject,
    controller: Controller<MainMenuId>,
    controls: ControlsController<MainMenuId>,
    state: MenuState,
    ui_camera: Camera,
    client_mouse_position: Vector2<f32>,
    animation: f32,
    controls_taken: Option<GameControl>,
    bindings: UiList<Binding>,
    settings_config: Stateful<GameSettings>,
    world_check_names: Vec<String>,
    worlds: UiList<WorldInfo>
}

impl Drop for MainMenu
{
    fn drop(&mut self)
    {
        if self.settings_config.changed()
        {
            eprintln!("saving new settings");
            let settings_s = some_or_return!(with_error(serde_json::to_string(self.settings_config.value())));

            if let Err(err) = fs::write(DEFAULT_SETTINGS_PATH, settings_s)
            {
                eprintln!("error saving settings: {err}");
            }
        }
    }
}

pub struct MainMenuInfo
{
    pub sliced_textures: Rc<HashMap<String, SlicedTexture>>,
    pub palettes: Vec<Palette>
}

impl MainMenu
{
    pub fn new(
        partial_info: &ObjectCreatePartialInfo,
        shaders: ProgramShaders,
        MainMenuInfo{
            sliced_textures,
            palettes
        }: MainMenuInfo
    ) -> Self
    {
        let controller = Controller::new(partial_info);

        let info = MenuClientInfo{
            address: TextboxInfo::new(String::new()),
            name: NameInfo::new(TextboxInfo::new_with_limit("stephanie".to_owned(), 30)),
            palette: ColorPalette::default(),
            online_mode: OnlineMode::Off,
            debug: cfg!(debug_assertions)
        };

        let ui_camera = Camera::new(partial_info.aspect(), -1.0..1.0);

        let worlds_path = PathBuf::from("worlds");

        let world_check_names = if worlds_path.exists()
        {
            fs::read_dir(worlds_path).map(|iter: ReadDir|
            {
                iter.filter_map(|x|
                {
                    let entry = (match x
                    {
                        Ok(x) => Some(x),
                        Err(err) =>
                        {
                            eprintln!("error loading world: {err}");

                            None
                        }
                    })?;

                    let world_name = entry.file_name();

                    Some(world_name.to_string_lossy().into_owned())
                }).collect::<Vec<_>>()
            }).unwrap_or_else(|err|
            {
                eprintln!("error reading worlds: {err}");

                Vec::new()
            })
        } else
        {
            Vec::new()
        };

        let mut worlds = world_check_names.iter().enumerate().filter_map(|(id, world_name)|
        {
            fn notify_none<T>(name: &str, x: Option<T>) -> Option<T>
            {
                if x.is_none()
                {
                    eprintln!("cant load info in {name}");
                }

                x
            }

            let world_save = {
                let name = format!("world `{world_name}`");
                notify_none(
                    &name,
                    load_world_file(name.clone(), &world_save_path(world_name), json_loader::<WorldSave>())
                )?
            };

            let player_save = {
                let name = format!("player `{world_name}`");
                notify_none(
                    &name,
                    load_world_file(
                        name.clone(),
                        &player_save_path(world_path(world_name), world_name),
                        json_loader::<EntityInfo>()
                    )
                )?
            };

            let display_name = player_save.named?;

            if world_save.version != VERSION
            {
                eprintln!(
                    "skipping {display_name}, version mismatch (save: {}, current: {VERSION})",
                    world_save.version
                );

                return None;
            }

            Some(WorldInfo{
                display_name,
                id
            })
        }).collect::<Vec<_>>();

        worlds.sort_by(|a, b| a.display_name.cmp(&b.display_name));

        let settings_config = load_settings_config();

        let current_bindings = settings_config.key_bindings.clone();

        let mut bindings = GameControl::iter().map(|control|
        {
            Binding{
                control,
                mapping: current_bindings.iter().find(|(_, check)| *check == control).map(|(x, _)| *x),
                duplicate: false
            }
        }).collect::<Vec<_>>();

        bindings.sort_by_key(|x| x.control);

        let controls = ControlsController::new(current_bindings);

        let mut this = Self{
            shaders,
            sliced_textures,
            palettes,
            fonts: partial_info.builder_wrapper.fonts().clone(),
            screen_object: client::create_screen_object(partial_info),
            controller,
            controls,
            state: MenuState::Main,
            ui_camera,
            client_mouse_position: Vector2::zeros(),
            animation: 0.0,
            controls_taken: None,
            bindings: bindings.into(),
            settings_config: settings_config.into(),
            world_check_names,
            worlds: worlds.into(),
            info
        };

        this.check_duplicates();

        this
    }

    pub fn rebind(&mut self, control: GameControl, key: KeyMapping)
    {
        if let Some(binding) = self.bindings.items.iter_mut().find(|x| x.control == control)
        {
            binding.mapping = Some(key);

            self.check_duplicates();

            self.settings_config.value_mut().key_bindings = self.bindings();
        }
    }

    fn check_duplicates(&mut self)
    {
        for i in 0..self.bindings.items.len()
        {
            let this_key = self.bindings.items[i].mapping;
            let is_duplicate = this_key.map(|key|
            {
                self.bindings.items.iter().enumerate().any(|(index, x)|
                {
                    if index == i
                    {
                        return false;
                    }

                    x.mapping.map(|x| x == key).unwrap_or(false)
                })
            }).unwrap_or(false);

            self.bindings.items[i].duplicate = is_duplicate;
        }
    }

    pub fn bindings(&self) -> Vec<(KeyMapping, GameControl)>
    {
        self.bindings.items.iter().filter_map(|x|
        {
            x.mapping.map(|key| (key, x.control))
        }).collect()
    }

    fn menu_button_width() -> UiElementSize<MainMenuId>
    {
        UiElementSize{
            minimum_size: Some(UiMinimumSize::FitChildren),
            size: UiSize::Rest(1.0)
        }
    }

    fn menu_button_height() -> UiElementSize<MainMenuId>
    {
        UiElementSize{
            minimum_size: Some(UiMinimumSize::Pixels(85.0)),
            size: UiSize::Absolute(BUTTON_SIZE)
        }
    }

    fn menu_button_padding_left() -> UiElementSize<MainMenuId>
    {
        0.013.into()
    }

    fn menu_button_padding_right() -> UiElementSize<MainMenuId>
    {
        0.01.into()
    }

    fn menu_font_size(screen_size: Vector2<f32>, height: f32) -> u32
    {
        (screen_size.max() * height * 0.6) as u32
    }

    fn update_main_button(
        controls: &mut UiControls<MainMenuId>,
        parent: TreeInserter<MainMenuId>,
        id: impl Fn(ButtonPartId) -> MainMenuId,
        name: &str
    ) -> bool
    {
        Self::update_button(controls, parent, id, ButtonInfo{
            name: name.to_owned(),
            width: Self::menu_button_width(),
            height: Self::menu_button_height(),
            body_width: UiSize::FitChildren.into(),
            override_font_size: None,
            padding_left: Self::menu_button_padding_left(),
            padding_right: Self::menu_button_padding_right(),
            align_left: true,
            disabled: false,
            invert_colors: false
        })
    }

    fn update_button(
        controls: &mut UiControls<MainMenuId>,
        parent: TreeInserter<MainMenuId>,
        id: impl Fn(ButtonPartId) -> MainMenuId,
        info: ButtonInfo
    ) -> bool
    {
        let colors@(primary_color, secondary_color) = if info.disabled
        {
            (ACCENT_COLOR_FADED, BACKGROUND_COLOR)
        } else
        {
            (ACCENT_COLOR, BACKGROUND_COLOR)
        };

        let (primary_color, secondary_color) = if info.invert_colors
        {
            (secondary_color, primary_color)
        } else
        {
            colors
        };

        let panel_id = id(ButtonPartId::Panel);
        let panel = parent.update(panel_id, UiElement{
            width: info.width,
            height: info.height,
            children_layout: if info.align_left { UiLayout::Horizontal } else { UiLayout::Vertical },
            ..Default::default()
        });

        let body = panel.update(id(ButtonPartId::Body), UiElement{
            width: info.body_width,
            height: UiSize::CopyElement(UiDirection::Vertical, 1.0, panel_id).into(),
            position: UiPosition::Inherit,
            children_layout: UiLayout::Horizontal,
            ..Default::default()
        });

        let inside_button = body.is_mouse_inside() && !info.disabled;

        let width = some_or_value!(body.try_width(), false);
        let height = some_or_value!(body.try_height(), false);

        let outer = panel.update(id(ButtonPartId::BarOuter), UiElement{
            width: width.into(),
            height: UiSize::CopyElement(UiDirection::Vertical, 1.0, panel_id).into(),
            position: UiPosition::Inherit,
            scissor: true,
            ..Default::default()
        });

        let font_size = info.override_font_size.unwrap_or_else(||
        {
            Self::menu_font_size(body.screen_size(), height)
        });

        let bar_id = id(ButtonPartId::Bar);

        if inside_button
        {
            let outside_offset = vector![-width, 0.0];

            let animation = if info.align_left
            {
                Animation{
                    position: Some(PositionAnimation{
                        offsets: Some(PositionOffsets{
                            start: outside_offset,
                            end: outside_offset
                        }),
                        start_mode: Connection::EaseOut{decay: 20.0, limit: None},
                        close_mode: Connection::EaseOut{decay: 35.0, limit: None},
                        ..Default::default()
                    }),
                    ..Default::default()
                }
            } else
            {
                let scaling = vector![0.0, 1.0];

                Animation{
                    scaling: Some(ScalingAnimation{
                        start_scaling: scaling,
                        start_mode: Scaling::EaseOut{decay: 20.0},
                        close_scaling: scaling,
                        close_mode: Scaling::EaseOut{decay: 35.0},
                        ..Default::default()
                    }),
                    ..Default::default()
                }
            };

            outer.update(bar_id, UiElement{
                texture: UiTexture::Solid,
                mix: Some(MixColorLch::color(secondary_color)),
                width: width.into(),
                height: UiSize::Rest(1.0).into(),
                position: UiPosition::Inherit,
                animation,
                ..Default::default()
            });
        }

        if body.input_of(&bar_id).exists()
        {
            if let Some(position) = body.input_of(&id(ButtonPartId::Text)).try_position()
            {
                panel.update(id(ButtonPartId::BarText), UiElement{
                    texture: UiTexture::Text(TextInfo::new_simple(font_size, info.name.clone())),
                    mix: Some(MixColorLch::color(primary_color)),
                    position: UiPosition::Absolute{position, align: UiPositionAlign::default()},
                    scissor_override: Some(bar_id),
                    ..UiElement::fit_content()
                });
            }
        }

        add_padding_horizontal(body, info.padding_left);

        body.update(id(ButtonPartId::Text), UiElement{
            texture: UiTexture::Text(TextInfo::new_simple(font_size, info.name)),
            mix: Some(MixColorLch::color(secondary_color)),
            ..UiElement::fit_content()
        });

        add_padding_horizontal(body, info.padding_right);

        inside_button && controls.take_click_down()
    }

    fn button_pad(parent: TreeInserter<MainMenuId>)
    {
        add_padding_vertical(parent, UiSize::Absolute(BUTTON_SIZE * 0.75).into())
    }

    fn reset_world_select(
        palettes_count: usize,
        info: &mut MenuClientInfo
    )
    {
        info.name.info.text = "stephanie".to_owned();
        info.palette = ColorPalette(fastrand::u32(..palettes_count as u32));
    }

    fn update_main(
        ui_info: UiInfo,
        menu: TreeInserter<MainMenuId>
    ) -> (MenuState, MenuAction)
    {
        let id = |part| MainMenuId::Main(part);

        let mut state = ui_info.state;
        let mut action = MenuAction::None;

        add_padding_vertical(menu, UiSize::Rest(0.25).into());

        let title_font_size = (menu.screen_size().max() * 0.08) as u32;

        let title_outer = menu.update(id(MainPartId::Title(AlignPartId::Outer)), UiElement{
            children_layout: UiLayout::Horizontal,
            ..Default::default()
        });

        let title_text = title_outer.update(id(MainPartId::Title(AlignPartId::Inner)), UiElement{
            texture: UiTexture::Text(TextInfo{
                font_size: title_font_size,
                text: TextBlocks::single(ACCENT_COLOR.into(), "stephanie".into()),
                outline: Some(TextOutline{color: BACKGROUND_COLOR.into(), size: 5})
            }),
            animation: Animation{
                scaling: Some(ScalingAnimation{
                    start_mode: Scaling::Spring(SpringScalingInfo{
                        start_velocity: vector![0.0, 1.0],
                        damping: 0.01,
                        strength: 100.0
                    }.into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            ..UiElement::fit_content()
        });

        add_padding_vertical(menu, UiSize::Rest(0.3).into());

        let buttons_panel_outer = menu.update(id(MainPartId::Buttons(AlignPartId::Outer)), UiElement{
            width: UiSize::Rest(1.0).into(),
            children_layout: UiLayout::Horizontal,
            ..Default::default()
        });

        let buttons_panel = {
            let width = match buttons_panel_outer.try_width()
            {
                Some(x) => x,
                None =>
                {
                    title_text.element().texture = UiTexture::None;

                    return (state, action);
                }
            };

            buttons_panel_outer.update(id(MainPartId::Buttons(AlignPartId::Inner)), UiElement{
                width: UiSize::Rest(1.0).into(),
                children_layout: UiLayout::Vertical,
                animation: Animation{
                    position: Some(PositionAnimation{
                        offsets: Some(PositionOffsets{
                            start: vector![-width, 0.0],
                            ..Default::default()
                        }),
                        start_mode: Connection::EaseOut{decay: 16.0, limit: None},
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                ..Default::default()
            })
        };

        let button_pad = || Self::button_pad(buttons_panel);

        if Self::update_main_button(ui_info.controls, buttons_panel, |part| id(MainPartId::Start(part)), "start")
        {
            state = MenuState::WorldSelect;

            Self::reset_world_select(ui_info.palettes.len(), ui_info.info);
        }

        button_pad();

        if Self::update_main_button(ui_info.controls, buttons_panel, |part| id(MainPartId::Options(part)), "options")
        {
            state = MenuState::Options;
        }

        button_pad();

        if Self::update_main_button(ui_info.controls, buttons_panel, |part| id(MainPartId::Quit(part)), "quit")
        {
            action = MenuAction::Quit;
        }

        add_padding_vertical(menu, UiSize::Rest(0.5).into());

        (state, action)
    }

    fn setting_button(
        ui_info: &mut UiInfo,
        parent: TreeInserter<MainMenuId>,
        id: impl Fn(ButtonPartId) -> MainMenuId,
        tooltip: Option<String>,
        text: String,
        value: String
    ) -> bool
    {
        let panel = parent.update(id(ButtonPartId::PanelOuter), UiElement{
            width: MainMenu::menu_button_width(),
            height: MainMenu::menu_button_height(),
            children_layout: UiLayout::Horizontal,
            ..Default::default()
        });

        let height = some_or_value!(panel.try_height(), false);

        let is_clicked = MainMenu::update_button(ui_info.controls, panel, &id, ButtonInfo{
            name: text.to_owned(),
            width: UiSize::FitChildren.into(),
            height: MainMenu::menu_button_height(),
            body_width: UiSize::FitChildren.into(),
            override_font_size: None,
            padding_left: MainMenu::menu_button_padding_left(),
            padding_right: 0.0.into(),
            align_left: true,
            disabled: false,
            invert_colors: false
        });

        add_padding_horizontal(panel, UiSize::Rest(1.0).into());

        let text_element = panel.update(id(ButtonPartId::TextValue), UiElement{
            texture: UiTexture::Text(TextInfo::new_simple(MainMenu::menu_font_size(panel.screen_size(), height), value)),
            mix: Some(MixColorLch::color(BACKGROUND_COLOR)),
            ..UiElement::fit_content()
        });

        add_padding_horizontal(panel, 0.1.into());

        if let Some(tooltip) = tooltip.as_ref()
        {
            if panel.is_mouse_inside()
            {
                let tooltip_panel = text_element.update(id(ButtonPartId::TooltipPanel), UiElement{
                    texture: UiTexture::Sliced(ui_info.sliced_textures["rounded"]),
                    mix: Some(MixColorLch::color(BACKGROUND_COLOR)),
                    position: UiPosition::Absolute{
                        position: panel.mouse_position(),
                        align: UiPositionAlign{
                            horizontal: AlignHorizontal::Left,
                            vertical: AlignVertical::Top
                        }
                    },
                    ..Default::default()
                });

                add_padding_horizontal(tooltip_panel, UiSize::Pixels(20.0).into());

                let tooltip_panel_inner = tooltip_panel.update(id(ButtonPartId::TooltipPanelInner), UiElement{
                    children_layout: UiLayout::Vertical,
                    ..Default::default()
                });

                add_padding_horizontal(tooltip_panel_inner, UiSize::Pixels(20.0).into());

                tooltip_panel_inner.update(id(ButtonPartId::Tooltip), UiElement{
                    texture: UiTexture::Text(TextInfo::new_simple(24, tooltip.clone())),
                    mix: Some(MixColorLch::color(ACCENT_COLOR)),
                    ..UiElement::fit_content()
                });

                add_padding_horizontal(tooltip_panel_inner, UiSize::Pixels(20.0).into());

                add_padding_horizontal(tooltip_panel, UiSize::Pixels(20.0).into());
            }
        }

        is_clicked
    }

    fn update_options_extras(
        mut ui_info: UiInfo,
        outer_menu: TreeInserter<MainMenuId>
    ) -> (MenuState, MenuAction)
    {
        let id = |part| MainMenuId::OptionsExtras(part);

        let mut state = ui_info.state;

        let menu = {
            let width = outer_menu.try_width().unwrap_or(0.0);

            outer_menu.update(id(OptionsPartId::Menu), UiElement{
                width: UiSize::Rest(1.0).into(),
                height: UiSize::Rest(1.0).into(),
                children_layout: UiLayout::Vertical,
                    animation: Animation{
                    position: Some(PositionAnimation{
                        offsets: Some(PositionOffsets{
                            start: vector![-width, 0.0],
                            ..Default::default()
                        }),
                        start_mode: Connection::EaseOut{decay: 16.0, limit: None},
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                ..Default::default()
            })
        };

        let button_pad = || Self::button_pad(menu);

        add_padding_vertical(menu, UiSize::Rest(1.0).into());

        {
            let value = (ui_info.info.online_mode.as_str()).to_owned();
            if Self::setting_button(
                &mut ui_info,
                menu,
                |part| id(OptionsPartId::OnlineModeToggle(part)),
                Some("makes the game run in multiplayer\nVERY BROKEN!!".to_owned()),
                "online mode".to_owned(),
                value
            )
            {
                ui_info.info.online_mode = ui_info.info.online_mode.next();
            }
        }

        button_pad();

        {
            let value = (if ui_info.info.debug { "on" } else { "off" }).to_owned();
            if Self::setting_button(
                &mut ui_info,
                menu,
                |part| id(OptionsPartId::DebugToggle(part)),
                None,
                "debug mode".to_owned(),
                value
            )
            {
                ui_info.info.debug = !ui_info.info.debug;
            }
        }

        button_pad();

        if Self::update_main_button(ui_info.controls, menu, |part| id(OptionsPartId::Back(part)), "back")
        {
            state = MenuState::Options;
        }

        add_padding_vertical(menu, UiSize::Rest(1.0).into());

        (state, MenuAction::None)
    }

    fn update_options(
        mut ui_info: UiInfo,
        outer_menu: TreeInserter<MainMenuId>
    ) -> (MenuState, MenuAction)
    {
        let id = |part| MainMenuId::Options(part);

        let mut state = ui_info.state;
        let mut action = MenuAction::None;

        let menu = {
            let width = outer_menu.try_width().unwrap_or(0.0);

            outer_menu.update(id(OptionsPartId::Menu), UiElement{
                width: UiSize::Rest(1.0).into(),
                height: UiSize::Rest(1.0).into(),
                children_layout: UiLayout::Vertical,
                    animation: Animation{
                    position: Some(PositionAnimation{
                        offsets: Some(PositionOffsets{
                            start: vector![-width, 0.0],
                            ..Default::default()
                        }),
                        start_mode: Connection::EaseOut{decay: 16.0, limit: None},
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                ..Default::default()
            })
        };

        let button_pad = || Self::button_pad(menu);

        add_padding_vertical(menu, UiSize::Rest(1.0).into());

        if Self::update_main_button(ui_info.controls, menu, |part| id(OptionsPartId::Controls(part)), "controls")
        {
            state = MenuState::Controls;
        }

        button_pad();

        {
            let value = (ui_info.settings_config.value().frame_limit.as_str()).to_owned();
            if Self::setting_button(
                &mut ui_info,
                menu,
                |part| id(OptionsPartId::FrameLimitToggle(part)),
                None,
                "frame limit".to_owned(),
                value
            )
            {
                let config = ui_info.settings_config.value_mut();
                config.frame_limit = config.frame_limit.next();

                action = MenuAction::SetFrameLimit(config.frame_limit);
            }
        }

        button_pad();

        if Self::update_main_button(ui_info.controls, menu, |part| id(OptionsPartId::Extras(part)), "extra")
        {
            state = MenuState::OptionsExtras;
        }

        button_pad();

        if Self::update_main_button(ui_info.controls, menu, |part| id(OptionsPartId::Back(part)), "back")
        {
            state = MenuState::Main;
        }

        add_padding_vertical(menu, UiSize::Rest(1.0).into());

        (state, action)
    }

    fn update_controls(
        ui_info: UiInfo,
        outer_menu: TreeInserter<MainMenuId>
    ) -> (MenuState, MenuAction)
    {
        let id = |part| MainMenuId::Controls(part);

        let mut state = ui_info.state;
        let mut action = MenuAction::None;

        if let MenuState::Controls = state
        {
            let panel_outer = outer_menu.update(id(ControlsPartId::PanelOuter), UiElement{
                height: UiSize::Rest(1.0).into(),
                children_layout: UiLayout::Vertical,
                ..Default::default()
            });

            add_padding_vertical(panel_outer, 0.02.into());

            let font_size = MEDIUM_TEXT_SIZE;
            let item_height = ui_info.fonts.text_height(font_size, panel_outer.screen_size().max());

            let panel_between = panel_outer.update(id(ControlsPartId::PanelBetween), UiElement{
                texture: UiTexture::Sliced(ui_info.sliced_textures["rounded"]),
                mix: Some(MixColorLch::color(BACKGROUND_COLOR)),
                height: UiSize::Rest(1.0).into(),
                children_layout: UiLayout::Vertical,
                animation: Animation{
                    position: Some(PositionAnimation{
                        offsets: Some(PositionOffsets{
                            start: vector![0.0, -1.0],
                            ..Default::default()
                        }),
                        start_mode: Connection::EaseOut{decay: 16.0, limit: None},
                        ..Default::default()
                    }),
                    mix: Some(MixAnimation{
                        start_mix: Some(Lcha{a: 0.0, ..BACKGROUND_COLOR}),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                ..Default::default()
            });

            let title = panel_between.update(id(ControlsPartId::Title), UiElement{
                children_layout: UiLayout::Vertical,
                ..Default::default()
            });

            title.update(id(ControlsPartId::TitleText), UiElement{
                texture: UiTexture::Text(TextInfo::new_simple(font_size, "controls rebinding")),
                mix: Some(MixColorLch::color(ACCENT_COLOR)),
                ..UiElement::fit_content()
            });

            add_padding_vertical(panel_between, UiSize::Pixels(TINY_PADDING).into());

            let outer_separator = panel_between.update(id(ControlsPartId::Separator(SeparatorPartId::Outer)), UiElement{
                width: UiSize::Rest(1.0).into(),
                height: UiSize::Pixels(SEPARATOR_SIZE).into(),
                ..Default::default()
            });

            add_padding_horizontal(outer_separator, UiSize::Pixels(MEDIUM_PADDING).into());
            outer_separator.update(id(ControlsPartId::Separator(SeparatorPartId::Body)), UiElement{
                texture: UiTexture::Solid,
                mix: Some(MixColorLch::color(ACCENT_COLOR)),
                width: UiSize::Rest(1.0).into(),
                height: UiSize::Rest(1.0).into(),
                ..Default::default()
            });
            add_padding_horizontal(outer_separator, UiSize::Pixels(MEDIUM_PADDING).into());

            add_padding_vertical(panel_between, UiSize::Pixels(TINY_PADDING).into());

            let panel = panel_between.update(id(ControlsPartId::Panel), UiElement{
                height: UiSize::Rest(1.0).into(),
                children_layout: UiLayout::Horizontal,
                ..Default::default()
            });

            add_padding_horizontal(panel, 0.03.into());

            let list_info = UiListInfo{
                controls: ui_info.controls,
                mouse_taken: false,
                item_height,
                padding: SMALL_PADDING,
                outer_width: UiSize::Pixels(600.0).into(),
                outer_height: UiSize::Rest(1.0).into(),
                dt: ui_info.dt
            };

            ui_info.bindings.update(panel, |part| id(ControlsPartId::List(part)), list_info, |info, parent, item, is_selected|
            {
                let id = |part| id(ControlsPartId::Button(item.control, part));

                let body = parent.update(id(ControlButtonPartId::Body), UiElement{
                    texture: UiTexture::Solid,
                    mix: Some(MixColorLch::color(if is_selected { ACCENT_COLOR } else { BACKGROUND_COLOR })),
                    width: UiElementSize{
                        minimum_size: Some(UiMinimumSize::FitChildren),
                        size: UiSize::Rest(1.0)
                    },
                    height: item_height.into(),
                    animation: Animation{
                        mix: Some(MixAnimation{
                            start_decay: MixDecay::all(20.0),
                            close_decay: MixDecay::all(9999.0),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    children_layout: UiLayout::Horizontal,
                    ..Default::default()
                });

                add_padding_horizontal(body, 0.005.into());

                body.update(id(ControlButtonPartId::Text), UiElement{
                    texture: UiTexture::Text(TextInfo::new_simple(font_size, item.control.name())),
                    mix: Some(MixColorLch::color(if is_selected { BACKGROUND_COLOR } else { ACCENT_COLOR })),
                    animation: Animation{
                        mix: Some(MixAnimation::default()),
                        ..Default::default()
                    },
                    ..UiElement::fit_content()
                });

                add_padding_horizontal(body, UiSize::Rest(1.0).into());

                let binding_name: Cow<'static, str> = item.mapping.map(|x|
                {
                    from_upper_camel(&x.to_string()).into()
                }).unwrap_or_else(|| "unbound".into());

                let binding_text = body.update(id(ControlButtonPartId::Binding), UiElement{
                    texture: UiTexture::Text(TextInfo{
                        font_size,
                        text: TextBlocks::single((if is_selected { BACKGROUND_COLOR } else { ACCENT_COLOR }).into(), binding_name),
                        outline: item.duplicate.then(|| TextOutline{color: RED_COLOR.into(), size: 2})
                    }),
                    height: UiSize::Rest(1.0).into(),
                    ..UiElement::fit_content()
                });

                add_padding_horizontal(body, 0.005.into());

                if is_selected && info.controls.take_click_down()
                {
                    *ui_info.controls_taken = Some(item.control);
                }

                if *ui_info.controls_taken == Some(item.control)
                {
                    binding_text.element().texture = UiTexture::Text(TextInfo::new_simple(font_size, "..."));
                }
            });

            add_padding_horizontal(panel, 0.03.into());

            let button_panel = panel_between.update(id(ControlsPartId::Buttons), UiElement{
                width: UiSize::Rest(1.0).into(),
                children_layout: UiLayout::Vertical,
                ..Default::default()
            });

            let back_clicked = {
                let padding: UiElementSize<_> = 0.005.into();

                Self::update_button(
                    ui_info.controls,
                    button_panel,
                    |part| id(ControlsPartId::Back(part)),
                    ButtonInfo{
                        name: "back".to_owned(),
                        width: UiSize::FitChildren.into(),
                        height: item_height.into(),
                        body_width: UiSize::FitChildren.into(),
                        override_font_size: Some(font_size),
                        padding_left: padding.clone(),
                        padding_right: padding,
                        align_left: false,
                        disabled: false,
                        invert_colors: true
                    }
                )
            };

            if back_clicked
            {
                state = MenuState::Options;
            }

            add_padding_vertical(panel, UiSize::Pixels(SMALL_PADDING).into());

            add_padding_vertical(panel_outer, 0.02.into());
        }

        if let Some(control) = ui_info.controls_taken
        {
            if let Some((key, _)) = ui_info.controls.controls.iter().find(|(_key, state)| state.is_down())
            {
                action = MenuAction::Rebind(*control, key.key);
                ui_info.controls_taken.take();
            }
        }

        (state, action)
    }

    fn update_world_create(
        ui_info: UiInfo,
        menu: TreeInserter<MainMenuId>
    ) -> (MenuState, MenuAction)
    {
        let id = |part| MainMenuId::WorldCreate(part);

        let mut state = ui_info.state;
        let mut action = MenuAction::None;

        let panel_padding = 0.05;
        let panel_padding_horizontal = 0.06;

        let panel_outer = menu.update(id(WorldCreatePartId::Panel), UiElement{
            texture: UiTexture::Sliced(ui_info.sliced_textures["rounded"]),
            mix: Some(MixColorLch::color(BACKGROUND_COLOR)),
            position: UiPosition::Absolute{position: Vector2::zeros(), align: UiPositionAlign::default()},
            children_layout: UiLayout::Horizontal,
            ..Default::default()
        });

        add_padding_horizontal(panel_outer, panel_padding_horizontal.into());

        let panel = panel_outer.update(id(WorldCreatePartId::PanelInner), UiElement{
            children_layout: UiLayout::Vertical,
            ..Default::default()
        });

        add_padding_vertical(panel, (panel_padding * 0.8).into());

        let font_size = (panel.screen_size().max() * 0.02) as u32;
        let font_height = ui_info.fonts.text_height(font_size, panel.screen_size().max());

        panel.update(id(WorldCreatePartId::Message), UiElement{
            texture: UiTexture::Text(TextInfo::new_simple(font_size, "who am i?")),
            mix: Some(MixColorLch::color(ACCENT_COLOR)),
            ..UiElement::fit_content()
        });

        add_padding_vertical(panel, 0.008.into());

        let textbox = panel.update(id(WorldCreatePartId::Textbox(TextboxPartId::Body)), UiElement{
            width: UiElementSize{
                minimum_size: Some(UiMinimumSize::FitChildren),
                size: UiSize::Rest(1.0)
            },
            children_layout: UiLayout::Vertical,
            ..Default::default()
        });

        ui_info.info.name.info.update(ui_info.dt);

        textbox_update(
            ui_info.controls,
            ui_info.fonts,
            |part| MainMenuId::WorldCreate(WorldCreatePartId::Textbox(part)),
            textbox,
            font_size,
            &mut ui_info.info.name.info
        );

        add_padding_vertical(panel, 0.012.into());

        panel.update(id(WorldCreatePartId::MessageColor), UiElement{
            texture: UiTexture::Text(TextInfo::new_simple(font_size, "my fav color is")),
            mix: Some(MixColorLch::color(ACCENT_COLOR)),
            ..UiElement::fit_content()
        });

        add_padding_vertical(panel, 0.008.into());

        let hair_colors_count = ui_info.palettes.iter().filter(|x| x.is_player_color).count();

        let per_row = 5;

        let row_height = 0.03;
        let border_pixels = 2.0;

        let outer_panel = panel.update(id(WorldCreatePartId::ColorsPanel), UiElement{
            texture: UiTexture::Solid,
            mix: Some(MixColorLch::color(WHITE_COLOR)),
            width: UiSize::Rest(1.0).into(),
            children_layout: UiLayout::Vertical,
            ..Default::default()
        });

        struct HoveredButtonInfo<'a>
        {
            button: TreeInserter<'a, MainMenuId>,
            button_id: MainMenuId,
            color: Lcha,
            index: usize
        }

        let mut hovered_button = None;

        let mut palette_panel = None;

        let mut palette_index = 0;

        (0..hair_colors_count).for_each(|index|
        {
            let color = ColorPalette(palette_index);

            palette_index += 1;

            if palette_index as usize != hair_colors_count
            {
                while !ui_info.palettes[palette_index as usize].is_player_color
                {
                    palette_index += 1;
                }
            }

            if index == 0
            {
                add_padding_vertical(outer_panel, UiSize::Pixels(border_pixels).into());
            }

            if (index % per_row) == 0
            {
                let row_panel = outer_panel.update(id(WorldCreatePartId::ColorsPanelRow(index)), UiElement{
                    width: UiSize::Rest(1.0).into(),
                    height: row_height.into(),
                    children_layout: UiLayout::Horizontal,
                    ..Default::default()
                });

                palette_panel = Some(row_panel);
            }

            let palette_panel = palette_panel.unwrap();

            let is_first_in_row = (index % per_row) == 0;

            let is_last = (index + 1) == hair_colors_count;
            let is_last_in_row = ((index % per_row) + 1) == per_row || is_last;

            if is_first_in_row
            {
                add_padding_horizontal(palette_panel, UiSize::Pixels(border_pixels).into());
            }

            let color_button_id = id(WorldCreatePartId::ColorsPanelColor(index));
            let color_button = palette_panel.update(color_button_id, UiElement{
                width: UiSize::Rest(1.0).into(),
                height: UiSize::Rest(1.0).into(),
                ..Default::default()
            });

            let is_hovered = color_button.is_mouse_inside();

            let [r, g, b] = ui_info.palettes[color.0 as usize].closest_get(4);
            let color_lcha = Lcha::from([r, g, b, 1.0]);

            if is_hovered
            {
                hovered_button = Some(HoveredButtonInfo{
                    button: color_button,
                    button_id: color_button_id,
                    color: color_lcha,
                    index
                });
            } else
            {
                let _visible_button_part = color_button.update(id(WorldCreatePartId::ColorsPanelColorHover(index, 0)), UiElement{
                    texture: UiTexture::Solid,
                    mix: Some(MixColorLch::color(color_lcha)),
                    width: UiSize::CopyElement(UiDirection::Horizontal, 1.0, color_button_id).into(),
                    height: UiSize::CopyElement(UiDirection::Vertical, 1.0, color_button_id).into(),
                    position: UiPosition::Offset(color_button_id, vector![0.0, 0.0]),
                    ..Default::default()
                });
            }

            if ui_info.info.palette == color && !is_hovered
            {
                let mut side = 2;

                let mut create_hover = |texture|
                {
                    color_button.update(id(WorldCreatePartId::ColorsPanelColorHover(index, side)), UiElement{
                        texture: UiTexture::Sliced(texture),
                        mix: Some(MixColorLch::color(WHITE_COLOR)),
                        width: UiSize::CopyElement(UiDirection::Horizontal, 1.0, color_button_id).into(),
                        height: UiSize::CopyElement(UiDirection::Vertical, 1.0, color_button_id).into(),
                        position: UiPosition::Inherit,
                        ..Default::default()
                    });

                    side += 1;
                };

                let is_first_row = (index / per_row) == 0;
                let is_last_row = (index / per_row) == ((hair_colors_count - 1) / per_row);

                if !is_first_in_row { create_hover(ui_info.sliced_textures["square_left"]); }
                if !is_last_in_row { create_hover(ui_info.sliced_textures["square_right"]); }
                if !is_first_row { create_hover(ui_info.sliced_textures["square_up"]); }
                if !is_last_row { create_hover(ui_info.sliced_textures["square_down"]); }
            }

            if is_hovered && ui_info.controls.take_click_down()
            {
                ui_info.info.palette = color;
            }

            if is_last_in_row
            {
                add_padding_horizontal(palette_panel, UiSize::Pixels(border_pixels).into());
            }

            if is_last
            {
                add_padding_vertical(outer_panel, UiSize::Pixels(border_pixels).into());
            }
        });

        if let Some(HoveredButtonInfo{button, button_id, color, index}) = hovered_button
        {
            let button_scale = 1.4;

            let aspect = button.try_width().zip(button.try_height()).map(|(w, h)| h / w).unwrap_or_default();

            let visible_button_part = menu.update(id(WorldCreatePartId::ColorsPanelColorHover(index, 0)), UiElement{
                texture: UiTexture::Solid,
                mix: Some(MixColorLch::color(color)),
                width: UiSize::CopyElement(UiDirection::Horizontal, button_scale, button_id).into(),
                height: UiSize::CopyElement(UiDirection::Vertical, button_scale, button_id).into(),
                position: UiPosition::Offset(button_id, vector![0.0, 0.0]),
                animation: Animation{
                    rotation: Some(RotationAnimation{
                        anchor: Default::default(),
                        kind: RotationAnimationKind::Wiggle(WiggleInfo{
                            speed: 7.0,
                            amount: std::f32::consts::PI * clamped_lerp(0.0, 0.05, aspect),
                            animation: ValueAnimation::EaseIn(1.1)
                        }.into())
                    }),
                    ..Default::default()
                },
                ..Default::default()
            });

            visible_button_part.update(id(WorldCreatePartId::ColorsPanelColorHover(index, 1)), UiElement{
                texture: UiTexture::Sliced(ui_info.sliced_textures["square"]),
                mix: Some(MixColorLch::color(WHITE_COLOR)),
                width: UiSize::Rest(1.0).into(),
                height: UiSize::Rest(1.0).into(),
                position: UiPosition::Inherit,
                ..Default::default()
            });
        }

        add_padding_vertical(panel, 0.015.into());

        let buttons = panel.update(id(WorldCreatePartId::Buttons), UiElement::default());

        if ui_info.info.name.last_text.as_ref().map(|x| *x != ui_info.info.name.info.text).unwrap_or(true)
        {
            ui_info.info.name.recalculate_allowed(ui_info.world_check_names);
        }

        let confirm_allowed = ui_info.info.name.is_allowed();

        let confirm_info = {
            let padding: UiElementSize<_> = 0.005.into();

            ButtonInfo{
                name: "confirm".to_owned(),
                width: UiSize::FitChildren.into(),
                height: font_height.into(),
                body_width: UiSize::FitChildren.into(),
                override_font_size: Some(font_size),
                padding_left: padding.clone(),
                padding_right: padding,
                align_left: false,
                disabled: !confirm_allowed,
                invert_colors: true
            }
        };

        let back_clicked = Self::update_button(
            ui_info.controls,
            buttons,
            |part| id(WorldCreatePartId::Back(part)),
            ButtonInfo{
                name: "back".to_owned(),
                disabled: false,
                ..confirm_info.clone()
            }
        );

        if back_clicked
        {
            state = MenuState::Main;
        }

        add_padding_horizontal(buttons, 0.005.into());

        let confirm_clicked = Self::update_button(
            ui_info.controls,
            buttons,
            |part| id(WorldCreatePartId::Confirm(part)),
            confirm_info
        );

        let confirm_clicked = confirm_clicked || ui_info.controls.take_key_down(KeyMapping::Keyboard(KeyCode::Enter));

        if confirm_clicked && confirm_allowed
        {
            if ui_info.info.online_mode == OnlineMode::Client
            {
                state = MenuState::AddressEnter;
            } else
            {
                action = MenuAction::Start;
            }
        }

        add_padding_vertical(panel, panel_padding.into());
        add_padding_horizontal(panel_outer, panel_padding_horizontal.into());

        (state, action)
    }

    fn update_address_enter(
        ui_info: UiInfo,
        menu: TreeInserter<MainMenuId>
    ) -> (MenuState, MenuAction)
    {
        let id = |part| MainMenuId::AddressEnter(part);

        let mut state = ui_info.state;
        let mut action = MenuAction::None;

        let panel_padding = 0.05;
        let panel_padding_horizontal = 0.06;

        let panel_outer = menu.update(id(AddressEnterPartId::Panel), UiElement{
            texture: UiTexture::Sliced(ui_info.sliced_textures["rounded"]),
            mix: Some(MixColorLch::color(BACKGROUND_COLOR)),
            position: UiPosition::Absolute{position: Vector2::zeros(), align: UiPositionAlign::default()},
            children_layout: UiLayout::Horizontal,
            ..Default::default()
        });

        add_padding_horizontal(panel_outer, panel_padding_horizontal.into());

        let panel = panel_outer.update(id(AddressEnterPartId::PanelInner), UiElement{
            children_layout: UiLayout::Vertical,
            ..Default::default()
        });

        add_padding_vertical(panel, (panel_padding * 0.8).into());

        let font_size = (panel.screen_size().max() * 0.02) as u32;
        let font_height = ui_info.fonts.text_height(font_size, panel.screen_size().max());

        panel.update(id(AddressEnterPartId::Message), UiElement{
            texture: UiTexture::Text(TextInfo::new_simple(font_size, "enter server address (ip:port format)")),
            mix: Some(MixColorLch::color(ACCENT_COLOR)),
            ..UiElement::fit_content()
        });

        add_padding_vertical(panel, 0.008.into());

        let textbox = panel.update(id(AddressEnterPartId::Textbox(TextboxPartId::Body)), UiElement{
            width: UiElementSize{
                minimum_size: Some(UiMinimumSize::FitChildren),
                size: UiSize::Rest(1.0)
            },
            children_layout: UiLayout::Vertical,
            ..Default::default()
        });

        ui_info.info.address.update(ui_info.dt);

        textbox_update(
            ui_info.controls,
            ui_info.fonts,
            |part| MainMenuId::AddressEnter(AddressEnterPartId::Textbox(part)),
            textbox,
            font_size,
            &mut ui_info.info.address
        );

        add_padding_vertical(panel, 0.01.into());

        let buttons = panel.update(id(AddressEnterPartId::Buttons), UiElement::default());

        let confirm_allowed = SocketAddr::from_str(&ui_info.info.address.text).is_ok();

        let confirm_info = {
            let padding: UiElementSize<_> = 0.005.into();

            ButtonInfo{
                name: "confirm".to_owned(),
                width: UiSize::FitChildren.into(),
                height: font_height.into(),
                body_width: UiSize::FitChildren.into(),
                override_font_size: Some(font_size),
                padding_left: padding.clone(),
                padding_right: padding,
                align_left: false,
                disabled: !confirm_allowed,
                invert_colors: true
            }
        };

        let back_clicked = Self::update_button(
            ui_info.controls,
            buttons,
            |part| id(AddressEnterPartId::Back(part)),
            ButtonInfo{
                name: "back".to_owned(),
                disabled: false,
                ..confirm_info.clone()
            }
        );

        if back_clicked
        {
            state = MenuState::Main;
        }

        add_padding_horizontal(buttons, 0.005.into());

        let confirm_clicked = Self::update_button(
            ui_info.controls,
            buttons,
            |part| id(AddressEnterPartId::Confirm(part)),
            confirm_info
        );

        let confirm_clicked = confirm_clicked || ui_info.controls.take_key_down(KeyMapping::Keyboard(KeyCode::Enter));

        if confirm_clicked && confirm_allowed
        {
            action = MenuAction::Start;
        }

        add_padding_vertical(panel, panel_padding.into());
        add_padding_horizontal(panel_outer, panel_padding_horizontal.into());

        (state, action)
    }

    fn update_world_select(
        ui_info: UiInfo,
        menu: TreeInserter<MainMenuId>
    ) -> (MenuState, MenuAction)
    {
        let id = |part| MainMenuId::WorldSelect(part);

        let mut state = ui_info.state;
        let mut action = MenuAction::None;

        if ui_info.worlds.items.is_empty()
        {
            state = MenuState::WorldCreate;
        } else
        {
            add_padding_vertical(menu, 0.05.into());

            let outer_panel = menu.update(id(WorldSelectPartId::PanelOuter), UiElement{
                texture: UiTexture::Sliced(ui_info.sliced_textures["rounded"]),
                mix: Some(MixColorLch::color(BACKGROUND_COLOR)),
                width: UiSize::FitChildren.into(),
                height: UiSize::Rest(1.0).into(),
                animation: Animation{
                    scaling: Some(ScalingAnimation{
                        start_mode: Scaling::EaseOut{decay: 20.0},
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                children_layout: UiLayout::Vertical,
                ..Default::default()
            });

            add_padding_vertical(outer_panel, UiSize::Pixels(SMALL_PADDING).into());

            let panel = outer_panel.update(id(WorldSelectPartId::Panel), UiElement{
                width: UiSize::FitChildren.into(),
                height: UiSize::Rest(1.0).into(),
                ..Default::default()
            });

            let font_size = MEDIUM_TEXT_SIZE;
            let item_height = ui_info.fonts.text_height(font_size, menu.screen_size().max());

            let list_info = UiListInfo{
                controls: ui_info.controls,
                mouse_taken: false,
                item_height,
                padding: SMALL_PADDING,
                outer_width: UiSize::FitChildren.into(),
                outer_height: UiSize::Rest(1.0).into(),
                dt: ui_info.dt
            };

            ui_info.worlds.update(panel, |part| id(WorldSelectPartId::List(part)), list_info, |info, parent, item, is_selected|
            {
                let id = |part| id(WorldSelectPartId::Button(item.id, part));

                let body = parent.update(id(WorldButtonPartId::Body), UiElement{
                    texture: UiTexture::Solid,
                    mix: Some(MixColorLch::color(if is_selected { ACCENT_COLOR } else { BACKGROUND_COLOR })),
                    height: item_height.into(),
                    animation: Animation{
                        mix: Some(MixAnimation::default()),
                        ..Default::default()
                    },
                    children_layout: UiLayout::Horizontal,
                    ..Default::default()
                });

                add_padding_horizontal(body, 0.005.into());
                body.update(id(WorldButtonPartId::Text), UiElement{
                    texture: UiTexture::Text(TextInfo::new_simple(font_size, item.display_name.clone())),
                    mix: Some(MixColorLch::color(if is_selected { BACKGROUND_COLOR } else { ACCENT_COLOR })),
                    animation: Animation{
                        mix: Some(MixAnimation::default()),
                        ..Default::default()
                    },
                    ..UiElement::fit_content()
                });
                add_padding_horizontal(body, 0.005.into());

                if is_selected && info.controls.take_click_down()
                {
                    ui_info.info.name.info = TextboxInfo::new(item.display_name.clone());

                    action = MenuAction::Start;
                }
            });

            let buttons = outer_panel.update(id(WorldSelectPartId::Buttons), UiElement{
                ..Default::default()
            });

            let create_info = {
                let padding: UiElementSize<_> = 0.005.into();

                ButtonInfo{
                    name: "create".to_owned(),
                    width: UiSize::FitChildren.into(),
                    height: item_height.into(),
                    body_width: UiSize::FitChildren.into(),
                    override_font_size: Some(font_size),
                    padding_left: padding.clone(),
                    padding_right: padding,
                    align_left: false,
                    disabled: false,
                    invert_colors: true
                }
            };

            let back_clicked = Self::update_button(
                ui_info.controls,
                buttons,
                |part| id(WorldSelectPartId::Back(part)),
                ButtonInfo{
                    name: "back".to_owned(),
                    ..create_info.clone()
                }
            );

            if back_clicked
            {
                state = MenuState::Main;
            }

            add_padding_horizontal(buttons, 0.005.into());

            let create_clicked = Self::update_button(
                ui_info.controls,
                buttons,
                |part| id(WorldSelectPartId::Create(part)),
                create_info
            );

            if create_clicked
            {
                state = MenuState::WorldCreate;
            }

            add_padding_vertical(outer_panel, UiSize::Pixels(SMALL_PADDING).into());
            add_padding_vertical(menu, 0.05.into());
        }

        (state, action)
    }

    pub fn update(
        &mut self,
        dt: f32
    ) -> MenuAction
    {
        let mut controls = self.controls.changed_this_frame();

        self.controller.as_inserter().element().children_layout = UiLayout::Horizontal;

        let align_left = match self.state
        {
            MenuState::Main | MenuState::Options | MenuState::OptionsExtras => true,
            MenuState::Controls | MenuState::WorldSelect | MenuState::WorldCreate | MenuState::AddressEnter => false
        };

        if align_left
        {
            add_padding_horizontal(self.controller.as_inserter(), 0.08.into());
        }

        let menu_screen = self.controller.update(MainMenuId::MenuScreen, UiElement{
            width: UiSize::Rest(1.0).into(),
            height: UiSize::Rest(1.0).into(),
            children_layout: if align_left { UiLayout::Horizontal } else { UiLayout::Vertical },
            ..Default::default()
        });

        let menu = {
            let (width, children_layout) = match self.state
            {
                MenuState::Options | MenuState::OptionsExtras => (UiSize::Rest(1.0).into(), UiLayout::Horizontal),
                _ => (UiSize::FitChildren.into(), UiLayout::Vertical)
            };

            menu_screen.update(MainMenuId::Menu, UiElement{
                width,
                height: UiSize::Rest(1.0).into(),
                children_layout,
                ..Default::default()
            })
        };

        let (next_state, action) = {
            let ui_info = UiInfo{
                controls: &mut controls,
                bindings: &mut self.bindings,
                settings_config: &mut self.settings_config,
                sliced_textures: &self.sliced_textures,
                palettes: &self.palettes,
                fonts: &self.fonts,
                info: &mut self.info,
                world_check_names: &self.world_check_names,
                worlds: &mut self.worlds,
                controls_taken: &mut self.controls_taken,
                state: self.state,
                dt
            };

            match self.state
            {
                MenuState::Main => Self::update_main(ui_info, menu),
                MenuState::Options => Self::update_options(ui_info, menu),
                MenuState::OptionsExtras => Self::update_options_extras(ui_info, menu),
                MenuState::Controls => Self::update_controls(ui_info, menu),
                MenuState::WorldSelect => Self::update_world_select(ui_info, menu),
                MenuState::WorldCreate => Self::update_world_create(ui_info, menu),
                MenuState::AddressEnter => Self::update_address_enter(ui_info, menu)
            }
        };

        if let MenuState::Main = self.state
        {
            let right_menu = menu_screen.update(MainMenuId::RightMenu, UiElement{
                width: UiSize::Rest(1.0).into(),
                height: UiSize::Rest(1.0).into(),
                children_layout: UiLayout::Vertical,
                ..Default::default()
            });

            add_padding_vertical(right_menu, UiSize::Rest(1.0).into());
            let vertical_menu = right_menu.update(MainMenuId::VerticalMenu, UiElement{
                width: UiSize::Rest(1.0).into(),
                children_layout: UiLayout::Horizontal,
                ..Default::default()
            });

            add_padding_horizontal(vertical_menu, UiSize::Rest(1.0).into());
            vertical_menu.update(MainMenuId::Version, UiElement{
                texture: UiTexture::Text(TextInfo{
                    font_size: SMALLEST_TEXT_SIZE,
                    text: TextBlocks::single(ACCENT_COLOR.into(), VERSION.to_string().into()),
                    outline: Some(TextOutline{color: BACKGROUND_COLOR.into(), size: 2})
                }),
                ..UiElement::fit_content()
            });
        }

        self.state = next_state;

        self.controls.consume_changed(controls).for_each(drop);

        self.animation = (self.animation + dt * 0.1).fract();

        action
    }

    pub fn update_buffers<'a>(
        &mut self,
        partial_info: UpdateBuffersPartialInfo<'a>,
        dt: Option<f32>
    ) -> UpdateBuffersPartialInfo<'a>
    {
        let mut info = partial_info.to_full(&self.ui_camera);

        if let Some(dt) = dt
        {
            self.controller.create_renders(&mut info, dt);
        }

        self.controller.update_buffers(&mut info);

        info.with_projection(Matrix4::identity(), |info|
        {
            self.screen_object.update_buffers(info);
        });

        info.partial
    }

    pub fn input(&mut self, control: Control) -> bool
    {
        self.controls.handle_input(control);

        false
    }

    pub fn mouse_move(&mut self, (x, y): (f64, f64))
    {
        let mouse_position = vector![x as f32, y as f32];
        self.client_mouse_position = mouse_position;

        let normalized_size = self.ui_camera.normalized_size();
        let position = mouse_position.component_mul(&normalized_size) - (normalized_size / 2.0);

        self.controller.set_mouse_position(position);
    }

    pub fn mouse_position(&self) -> Vector2<f32>
    {
        self.client_mouse_position
    }

    pub fn draw(&mut self, mut info: DrawInfo)
    {
        info.next_subpass();
        info.next_subpass();

        info.next_subpass();

        info.bind_pipeline(self.shaders.menu_background);

        info.push_constants(BackgroundInfo{animation: self.animation});

        self.screen_object.draw(&mut info);

        info.next_subpass();

        info.bind_pipeline(self.shaders.ui);

        self.controller.draw(&mut info, &UiShaders{ui: self.shaders.ui, ui_fill: self.shaders.ui_fill});

        info.next_subpass();
    }

    pub fn resize(&mut self, aspect: f32)
    {
        self.ui_camera.resize(aspect);
    }
}
