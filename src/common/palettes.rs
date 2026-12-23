use serde::{Serialize, Deserialize};


#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ColorPalette(pub u32);

#[derive(Debug, Clone, Deserialize)]
pub struct PaletteRawInfo
{
    pub name: String,
    pub is_player_color: bool,
    pub colors: Vec<String>
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Palette
{
    pub name: String,
    pub is_player_color: bool,
    pub colors: Vec<[f32; 3]>
}

impl Palette
{
    pub fn closest_get(&self, index: usize) -> [f32; 3]
    {
        self.colors[(self.colors.len() - 1).min(index)]
    }
}
