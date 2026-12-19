//! Notes, part 1 (src/app/(app)/notes/*, src/components/notes/NotesSidebar.tsx, NotesHome.tsx, NotesPages.tsx,
//! SearchDialog.tsx, NewSpaceModal.tsx, MoveModal.tsx and the reading view of PageEditor.tsx / Blocks.tsx).
//! Figma: Notes — Home 2100:7695, sidebar, Page editor 2101:7833. Pages open read-only here: the editor, comments,
//! sharing and history come in the next part.
use crate::notes_inline::{inline_tokens, Tok};
use crate::{api, projects::Modal, ui::{self, fill, lucide, Confirm, Svg}, Avatar};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::{Outlet, A};
use leptos_router::hooks::{use_location, use_navigate, use_params_map, use_query_map};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::rc::Rc;
use wasm_bindgen::{closure::Closure, JsCast, JsValue};

fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or_default().to_string() }
fn b(v: &Value, k: &str) -> bool { v[k].as_bool().unwrap_or(false) }
fn arr(v: &Value, k: &str) -> Vec<Value> { v[k].as_array().cloned().unwrap_or_default() }
fn enc(s: &str) -> String { js_sys::encode_uri_component(s).as_string().unwrap_or_default() }

/// The filled icons from src/components/ui/filled-icons.tsx.
mod fi {
    pub const PLUS_CIRCLE: (&str, &str) = ("0 0 16 16", "M8 1.5C6.71442 1.5 5.45771 1.88122 4.38879 2.59545C3.31987 3.30968 2.48675 4.32484 1.99478 5.51256C1.50281 6.70028 1.37409 8.00721 1.6249 9.26809C1.8757 10.529 2.49476 11.6872 3.40381 12.5962C4.31285 13.5052 5.47104 14.1243 6.73191 14.3751C7.99279 14.6259 9.29972 14.4972 10.4874 14.0052C11.6752 13.5132 12.6903 12.6801 13.4046 11.6112C14.1188 10.5423 14.5 9.28558 14.5 8C14.4979 6.27675 13.8123 4.6247 12.5938 3.40618C11.3753 2.18766 9.72325 1.50215 8 1.5ZM10.5 8.5H8.5V10.5C8.5 10.6326 8.44732 10.7598 8.35355 10.8536C8.25979 10.9473 8.13261 11 8 11C7.86739 11 7.74021 10.9473 7.64645 10.8536C7.55268 10.7598 7.5 10.6326 7.5 10.5V8.5H5.5C5.36739 8.5 5.24021 8.44732 5.14645 8.35355C5.05268 8.25979 5 8.13261 5 8C5 7.86739 5.05268 7.74021 5.14645 7.64645C5.24021 7.55268 5.36739 7.5 5.5 7.5H7.5V5.5C7.5 5.36739 7.55268 5.24021 7.64645 5.14645C7.74021 5.05268 7.86739 5 8 5C8.13261 5 8.25979 5.05268 8.35355 5.14645C8.44732 5.24021 8.5 5.36739 8.5 5.5V7.5H10.5C10.6326 7.5 10.7598 7.55268 10.8536 7.64645C10.9473 7.74021 11 7.86739 11 8C11 8.13261 10.9473 8.25979 10.8536 8.35355C10.7598 8.44732 10.6326 8.5 10.5 8.5Z");
    pub const PENCIL: (&str, &str) = ("0 0 16 16", "M14.2069 4.58563L11.4144 1.7925C11.3215 1.69962 11.2113 1.62594 11.0899 1.57567C10.9686 1.5254 10.8385 1.49953 10.7072 1.49953C10.5758 1.49953 10.4458 1.5254 10.3245 1.57567C10.2031 1.62594 10.0929 1.69962 10 1.7925L2.29312 9.5C2.19986 9.59252 2.12592 9.70266 2.0756 9.82401C2.02528 9.94536 1.99958 10.0755 2 10.2069V13C2 13.2652 2.10536 13.5196 2.29289 13.7071C2.48043 13.8946 2.73478 14 3 14H5.79313C5.9245 14.0004 6.05464 13.9747 6.17599 13.9244C6.29734 13.8741 6.40748 13.8001 6.5 13.7069L14.2069 6C14.2998 5.90714 14.3734 5.79689 14.4237 5.67555C14.474 5.55421 14.4998 5.42415 14.4998 5.29281C14.4998 5.16147 14.474 5.03142 14.4237 4.91008C14.3734 4.78874 14.2998 4.67849 14.2069 4.58563ZM12 6.7925L9.20688 4L10.7069 2.5L13.5 5.2925L12 6.7925Z");
    pub const TRASH: (&str, &str) = ("0 0 14 14", "M11.8125 2.625H9.625V2.1875C9.625 1.8394 9.48672 1.50556 9.24058 1.25942C8.99444 1.01328 8.6606 0.875 8.3125 0.875H5.6875C5.3394 0.875 5.00556 1.01328 4.75942 1.25942C4.51328 1.50556 4.375 1.8394 4.375 2.1875V2.625H2.1875C2.07147 2.625 1.96019 2.67109 1.87814 2.75314C1.79609 2.83519 1.75 2.94647 1.75 3.0625C1.75 3.17853 1.79609 3.28981 1.87814 3.37186C1.96019 3.45391 2.07147 3.5 2.1875 3.5H2.625V11.375C2.625 11.6071 2.71719 11.8296 2.88128 11.9937C3.04538 12.1578 3.26794 12.25 3.5 12.25H10.5C10.7321 12.25 10.9546 12.1578 11.1187 11.9937C11.2828 11.8296 11.375 11.6071 11.375 11.375V3.5H11.8125C11.9285 3.5 12.0398 3.45391 12.1219 3.37186C12.2039 3.28981 12.25 3.17853 12.25 3.0625C12.25 2.94647 12.2039 2.83519 12.1219 2.75314C12.0398 2.67109 11.9285 2.625 11.8125 2.625ZM6.125 9.1875C6.125 9.30353 6.07891 9.41481 5.99686 9.49686C5.91481 9.57891 5.80353 9.625 5.6875 9.625C5.57147 9.625 5.46019 9.57891 5.37814 9.49686C5.29609 9.41481 5.25 9.30353 5.25 9.1875V5.6875C5.25 5.57147 5.29609 5.46019 5.37814 5.37814C5.46019 5.29609 5.57147 5.25 5.6875 5.25C5.80353 5.25 5.91481 5.29609 5.99686 5.37814C6.07891 5.46019 6.125 5.57147 6.125 5.6875V9.1875ZM8.75 9.1875C8.75 9.30353 8.70391 9.41481 8.62186 9.49686C8.53981 9.57891 8.42853 9.625 8.3125 9.625C8.19647 9.625 8.08519 9.57891 8.00314 9.49686C7.92109 9.41481 7.875 9.30353 7.875 9.1875V5.6875C7.875 5.57147 7.92109 5.46019 8.00314 5.37814C8.08519 5.29609 8.19647 5.25 8.3125 5.25C8.42853 5.25 8.53981 5.29609 8.62186 5.37814C8.70391 5.46019 8.75 5.57147 8.75 5.6875V9.1875ZM8.75 2.625H5.25V2.1875C5.25 2.07147 5.29609 1.96019 5.37814 1.87814C5.46019 1.79609 5.57147 1.75 5.6875 1.75H8.3125C8.42853 1.75 8.53981 1.79609 8.62186 1.87814C8.70391 1.96019 8.75 2.07147 8.75 2.1875V2.625Z");
    pub const SEARCH: (&str, &str) = ("0 0 16 16", "M10.5 7C10.5 7.69223 10.2947 8.36892 9.91014 8.9445C9.52556 9.52007 8.97893 9.96867 8.33939 10.2336C7.69985 10.4985 6.99612 10.5678 6.31718 10.4327C5.63825 10.2977 5.01461 9.96436 4.52513 9.47487C4.03564 8.98539 3.7023 8.36175 3.56725 7.68282C3.4322 7.00388 3.50151 6.30015 3.76642 5.66061C4.03133 5.02107 4.47993 4.47444 5.0555 4.08986C5.63108 3.70527 6.30777 3.5 7 3.5C7.92826 3.5 8.8185 3.86875 9.47487 4.52513C10.1313 5.1815 10.5 6.07174 10.5 7ZM14.3537 14.3538C14.3073 14.4002 14.2522 14.4371 14.1915 14.4623C14.1308 14.4874 14.0657 14.5004 14 14.5004C13.9343 14.5004 13.8692 14.4874 13.8085 14.4623C13.7478 14.4371 13.6927 14.4002 13.6462 14.3538L10.5175 11.2244C9.42944 12.1296 8.03431 12.5805 6.62229 12.4833C5.21027 12.3861 3.89007 11.7483 2.93631 10.7025C1.98254 9.65679 1.46862 8.28362 1.50146 6.86864C1.5343 5.45366 2.11136 4.10581 3.11261 3.10544C4.11387 2.10507 5.46223 1.5292 6.87724 1.49762C8.29224 1.46603 9.66496 1.98116 10.7099 2.93585C11.7547 3.89054 12.3914 5.2113 12.4873 6.6234C12.5833 8.0355 12.1312 9.43024 11.225 10.5175L14.3537 13.6462C14.4002 13.6927 14.4371 13.7478 14.4623 13.8085C14.4874 13.8692 14.5004 13.9343 14.5004 14C14.5004 14.0657 14.4874 14.1308 14.4623 14.1915C14.4371 14.2522 14.4002 14.3073 14.3537 14.3538ZM7 11.5C7.89002 11.5 8.76004 11.2361 9.50007 10.7416C10.2401 10.2471 10.8169 9.54434 11.1575 8.72208C11.4981 7.89981 11.5872 6.99501 11.4135 6.12209C11.2399 5.24918 10.8113 4.44736 10.182 3.81802C9.55264 3.18868 8.75082 2.7601 7.87791 2.58647C7.00499 2.41283 6.10019 2.50195 5.27792 2.84254C4.45566 3.18314 3.75285 3.75991 3.25839 4.49993C2.76392 5.23995 2.5 6.10998 2.5 7C2.50132 8.19307 2.97585 9.33689 3.81948 10.1805C4.66311 11.0241 5.80693 11.4987 7 11.5Z");
    pub const COPY: (&str, &str) = ("0 0 16 16", "M13.5 2H5.5C5.36739 2 5.24021 2.05268 5.14645 2.14645C5.05268 2.24021 5 2.36739 5 2.5V5H2.5C2.36739 5 2.24021 5.05268 2.14645 5.14645C2.05268 5.24021 2 5.36739 2 5.5V13.5C2 13.6326 2.05268 13.7598 2.14645 13.8536C2.24021 13.9473 2.36739 14 2.5 14H10.5C10.6326 14 10.7598 13.9473 10.8536 13.8536C10.9473 13.7598 11 13.6326 11 13.5V11H13.5C13.6326 11 13.7598 10.9473 13.8536 10.8536C13.9473 10.7598 14 10.6326 14 10.5V2.5C14 2.36739 13.9473 2.24021 13.8536 2.14645C13.7598 2.05268 13.6326 2 13.5 2ZM13 10H11V5.5C11 5.36739 10.9473 5.24021 10.8536 5.14645C10.7598 5.05268 10.6326 5 10.5 5H6V3H13V10Z");
    pub const CARET_DOWN: (&str, &str) = ("0 0 16 16", "M13.3538 6.35375L8.35375 11.3538C8.30731 11.4002 8.25217 11.4371 8.19147 11.4623C8.13077 11.4874 8.06571 11.5004 8 11.5004C7.93429 11.5004 7.86923 11.4874 7.80853 11.4623C7.74783 11.4371 7.69269 11.4002 7.64625 11.3538L2.64625 6.35375C2.57624 6.28382 2.52856 6.1947 2.50924 6.09765C2.48991 6.00061 2.49981 5.90002 2.53769 5.8086C2.57556 5.71719 2.63971 5.63908 2.72201 5.58414C2.80431 5.5292 2.90105 5.49992 3 5.5H13C13.0989 5.49992 13.1957 5.5292 13.278 5.58414C13.3603 5.63908 13.4244 5.71719 13.4623 5.8086C13.5002 5.90002 13.5101 6.00061 13.4908 6.09765C13.4714 6.1947 13.4238 6.28382 13.3538 6.35375Z");
    pub const CARET_RIGHT: (&str, &str) = ("0 0 16 16", "M11.3538 8.35375L6.35375 13.3538C6.28382 13.4238 6.1947 13.4714 6.09765 13.4908C6.00061 13.5101 5.90002 13.5002 5.8086 13.4623C5.71719 13.4244 5.63908 13.3603 5.58414 13.278C5.5292 13.1957 5.49992 13.0989 5.5 13V3C5.49992 2.90105 5.5292 2.80431 5.58414 2.72201C5.63908 2.63971 5.71719 2.57556 5.8086 2.53769C5.90002 2.49981 6.00061 2.48991 6.09765 2.50924C6.1947 2.52856 6.28382 2.57624 6.35375 2.64625L11.3538 7.64625C11.4002 7.69269 11.4371 7.74783 11.4623 7.80853C11.4874 7.86923 11.5004 7.93429 11.5004 8C11.5004 8.06571 11.4874 8.13077 11.4623 8.19147C11.4371 8.25217 11.4002 8.30731 11.3538 8.35375Z");
    pub const NOTEBOOK: (&str, &str) = ("0 0 16 16", "M13 2H3C2.73478 2 2.48043 2.10536 2.29289 2.29289C2.10536 2.48043 2 2.73478 2 3V13C2 13.2652 2.10536 13.5196 2.29289 13.7071C2.48043 13.8946 2.73478 14 3 14H13C13.2652 14 13.5196 13.8946 13.7071 13.7071C13.8946 13.5196 14 13.2652 14 13V3C14 2.73478 13.8946 2.48043 13.7071 2.29289C13.5196 2.10536 13.2652 2 13 2ZM5 13H3V3H5V13ZM11 9.5H7C6.86739 9.5 6.74021 9.44732 6.64645 9.35355C6.55268 9.25979 6.5 9.13261 6.5 9C6.5 8.86739 6.55268 8.74021 6.64645 8.64645C6.74021 8.55268 6.86739 8.5 7 8.5H11C11.1326 8.5 11.2598 8.55268 11.3536 8.64645C11.4473 8.74021 11.5 8.86739 11.5 9C11.5 9.13261 11.4473 9.25979 11.3536 9.35355C11.2598 9.44732 11.1326 9.5 11 9.5ZM11 7.5H7C6.86739 7.5 6.74021 7.44732 6.64645 7.35355C6.55268 7.25979 6.5 7.13261 6.5 7C6.5 6.86739 6.55268 6.74021 6.64645 6.64645C6.74021 6.55268 6.86739 6.5 7 6.5H11C11.1326 6.5 11.2598 6.55268 11.3536 6.64645C11.4473 6.74021 11.5 6.86739 11.5 7C11.5 7.13261 11.4473 7.25979 11.3536 7.35355C11.2598 7.44732 11.1326 7.5 11 7.5Z");
    pub const GRID: (&str, &str) = ("0 0 16 16", "M7.5 3.5V6.5C7.5 6.76522 7.39464 7.01957 7.20711 7.20711C7.01957 7.39464 6.76522 7.5 6.5 7.5H3.5C3.23478 7.5 2.98043 7.39464 2.79289 7.20711C2.60536 7.01957 2.5 6.76522 2.5 6.5V3.5C2.5 3.23478 2.60536 2.98043 2.79289 2.79289C2.98043 2.60536 3.23478 2.5 3.5 2.5H6.5C6.76522 2.5 7.01957 2.60536 7.20711 2.79289C7.39464 2.98043 7.5 3.23478 7.5 3.5ZM12.5 2.5H9.5C9.23478 2.5 8.98043 2.60536 8.79289 2.79289C8.60536 2.98043 8.5 3.23478 8.5 3.5V6.5C8.5 6.76522 8.60536 7.01957 8.79289 7.20711C8.98043 7.39464 9.23478 7.5 9.5 7.5H12.5C12.7652 7.5 13.0196 7.39464 13.2071 7.20711C13.3946 7.01957 13.5 6.76522 13.5 6.5V3.5C13.5 3.23478 13.3946 2.98043 13.2071 2.79289C13.0196 2.60536 12.7652 2.5 12.5 2.5ZM6.5 8.5H3.5C3.23478 8.5 2.98043 8.60536 2.79289 8.79289C2.60536 8.98043 2.5 9.23478 2.5 9.5V12.5C2.5 12.7652 2.60536 13.0196 2.79289 13.2071C2.98043 13.3946 3.23478 13.5 3.5 13.5H6.5C6.76522 13.5 7.01957 13.3946 7.20711 13.2071C7.39464 13.0196 7.5 12.7652 7.5 12.5V9.5C7.5 9.23478 7.39464 8.98043 7.20711 8.79289C7.01957 8.60536 6.76522 8.5 6.5 8.5ZM12.5 8.5H9.5C9.23478 8.5 8.98043 8.60536 8.79289 8.79289C8.60536 8.98043 8.5 9.23478 8.5 9.5V12.5C8.5 12.7652 8.60536 13.0196 8.79289 13.2071C8.98043 13.3946 9.23478 13.5 9.5 13.5H12.5C12.7652 13.5 13.0196 13.3946 13.2071 13.2071C13.3946 13.0196 13.5 12.7652 13.5 12.5V9.5C13.5 9.23478 13.3946 8.98043 13.2071 8.79289C13.0196 8.60536 12.7652 8.5 12.5 8.5Z");
    pub const BELL: (&str, &str) = ("0 0 16 16", "M13.8625 10.9963C13.5156 10.3988 13 8.70813 13 6.5C13 5.17392 12.4732 3.90215 11.5355 2.96447C10.5979 2.02678 9.32608 1.5 8 1.5C6.67392 1.5 5.40215 2.02678 4.46447 2.96447C3.52678 3.90215 3 5.17392 3 6.5C3 8.70875 2.48375 10.3988 2.13687 10.9963C2.04829 11.1482 2.00133 11.3207 2.00073 11.4966C2.00013 11.6724 2.0459 11.8453 2.13344 11.9978C2.22097 12.1503 2.34717 12.277 2.49932 12.3652C2.65146 12.4534 2.82416 12.4999 3 12.5H5.55062C5.66598 13.0645 5.97276 13.5718 6.41908 13.9361C6.8654 14.3004 7.42386 14.4994 8 14.4994C8.57614 14.4994 9.1346 14.3004 9.58092 13.9361C10.0272 13.5718 10.334 13.0645 10.4494 12.5H13C13.1758 12.4998 13.3484 12.4532 13.5005 12.365C13.6525 12.2768 13.7786 12.15 13.8661 11.9975C13.9536 11.845 13.9993 11.6722 13.9986 11.4964C13.998 11.3206 13.9511 11.1481 13.8625 10.9963ZM8 13.5C7.68989 13.4999 7.38743 13.4037 7.13425 13.2246C6.88107 13.0455 6.68962 12.7924 6.58625 12.5H9.41375C9.31038 12.7924 9.11893 13.0455 8.86575 13.2246C8.61257 13.4037 8.31011 13.4999 8 13.5Z");
}

/// Lucide bodies used only here.
mod lc {
    pub const BELL: &str = r#"<path d="M10.268 21a2 2 0 0 0 3.464 0"/><path d="M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326"/>"#;
    pub const FILE_UP: &str = r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M12 12v6"/><path d="m15 15-3-3-3 3"/>"#;
    pub const NOTEBOOK: &str = r#"<path d="M2 6h4"/><path d="M2 10h4"/><path d="M2 14h4"/><path d="M2 18h4"/><rect width="16" height="20" x="4" y="2" rx="2"/><path d="M16 2v20"/>"#;
    pub const STAR: &str = r#"<path d="M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.123 2.123 0 0 0 1.595 1.16l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.123 2.123 0 0 0-.611 1.878l.882 5.14a.53.53 0 0 1-.771.56l-4.618-2.428a2.122 2.122 0 0 0-1.973 0L6.396 21.01a.53.53 0 0 1-.77-.56l.881-5.139a2.122 2.122 0 0 0-.611-1.879L2.16 9.795a.53.53 0 0 1 .294-.906l5.165-.755a2.122 2.122 0 0 0 1.597-1.16z"/>"#;
    pub const LINK_2: &str = r#"<path d="M9 17H7A5 5 0 0 1 7 7h2"/><path d="M15 7h2a5 5 0 1 1 0 10h-2"/><line x1="8" x2="16" y1="12" y2="12"/>"#;
    pub const FOLDER_INPUT: &str = r#"<path d="M2 9V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H20a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-1"/><path d="M2 13h10"/><path d="m9 16 3-3-3-3"/>"#;
    pub const SQUARE_CHECK: &str = r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="m9 12 2 2 4-4"/>"#;
    pub const SIGNATURE: &str = r#"<path d="m21 17-2.156-1.868A.5.5 0 0 0 18 15.5v.5a1 1 0 0 1-1 1h-2a1 1 0 0 1-1-1c0-2.545-3.991-3.97-8.5-4a1 1 0 0 0 0 5c4.153 0 4.745-11.295 5.708-13.5a2.5 2.5 0 1 1 3.31 3.284"/><path d="M3 21h18"/>"#;
}

// ───────────── Shared state ─────────────

/// The Notes layout: sidebar data, a tick that makes every Notes screen reload, the search and new-space dialogs.
#[derive(Clone, Copy)]
struct Ctx {
    side: RwSignal<Option<Value>>,
    tick: RwSignal<u32>,
    search: RwSignal<bool>,
    new_space: RwSignal<bool>,
    t: ui::Toasts,
    nav: StoredValue<Rc<dyn Fn(&str)>, LocalStorage>,
}
impl Ctx {
    fn refresh(&self) { self.tick.try_update(|t| *t += 1); }
    fn go(&self, path: &str) { if let Some(f) = self.nav.try_get_value() { f(path) } }
}
fn ctx() -> Ctx { expect_context::<Ctx>() }

/// POST and report a failure as a toast.
async fn call(t: ui::Toasts, path: String, body: Value) -> Option<Value> {
    match api::post::<Value, _>(&path, &body).await {
        Ok(v) => Some(v),
        Err(e) => { if !e.signed_out() { t.error(e.error); } None }
    }
}

/// Create a page and open it (createPage).
fn new_page(c: Ctx, body: Value) {
    spawn_local(async move {
        if let Some(r) = call(c.t, "/api/notes/pages".into(), body).await {
            c.refresh();
            c.go(&format!("/notes/p/{}", s(&r, "id")));
        }
    });
}

/// GET a Notes screen; reloads when its path changes and whenever the layout ticks.
fn loader(c: Ctx, path: impl Fn() -> Option<String> + Send + Sync + 'static) -> (RwSignal<Option<Value>>, RwSignal<Option<String>>) {
    let data = RwSignal::new(None::<Value>);
    let err = RwSignal::new(None::<String>);
    let seq = StoredValue::new(0u32);
    let last = StoredValue::new(String::new());
    Effect::new(move |_| {
        c.tick.get();
        let Some(p) = path() else { return };
        if last.get_value() != p { data.set(None); err.set(None); last.set_value(p.clone()); }
        let n = seq.get_value() + 1;
        seq.set_value(n);
        spawn_local(async move {
            let r = api::get::<Value>(&p).await;
            if seq.try_get_value() != Some(n) { return; }
            match r {
                Ok(v) => { err.try_set(None); data.try_set(Some(v)); }
                Err(e) => if !e.signed_out() { err.try_set(Some(e.error)); },
            }
        });
    });
    (data, err)
}

fn js_get(o: &JsValue, k: &str) -> JsValue { js_sys::Reflect::get(o, &JsValue::from_str(k)).unwrap_or(JsValue::UNDEFINED) }
fn copy_text(text: &str) {
    let nav = js_get(&window().into(), "navigator");
    let clip = js_get(&nav, "clipboard");
    if let Ok(f) = js_get(&clip, "writeText").dyn_into::<js_sys::Function>() { let _ = f.call1(&clip, &JsValue::from_str(text)); }
}
/// Link targets: http/https/mailto, or a path in the app (inline.tsx safeHref).
fn safe_href(url: &str) -> Option<String> {
    if url.starts_with('/') && !url.starts_with("//") && !url.chars().any(char::is_whitespace) { return Some(url.into()); }
    let ctor = js_get(&js_sys::global(), "URL").dyn_into::<js_sys::Function>().ok()?;
    let u = js_sys::Reflect::construct(&ctor, &js_sys::Array::of1(&JsValue::from_str(url))).ok()?;
    match js_get(&u, "protocol").as_string()?.as_str() { "https:" | "http:" | "mailto:" => js_get(&u, "href").as_string(), _ => None }
}

// ───────────── Formatting (src/lib/notes/format.ts) ─────────────

const DAY_MS: f64 = 864e5;
fn same_day(a: &js_sys::Date, b: &js_sys::Date) -> bool { a.get_full_year() == b.get_full_year() && a.get_month() == b.get_month() && a.get_date() == b.get_date() }
/// "4 min ago" · "today" · "yesterday" · "Mon" · "21 Nov"
fn when(iso: &str) -> String {
    let d = ui::date(iso);
    let now = js_sys::Date::new_0();
    let mins = ((now.get_time() - d.get_time()) / 60000.0).round();
    if mins < 1.0 { return "just now".into(); }
    if mins < 60.0 { return format!("{mins} min ago"); }
    if same_day(&d, &now) { return if mins < 180.0 { format!("{} h ago", (mins / 60.0).round()) } else { "today".into() }; }
    let y = js_sys::Date::new(&JsValue::from_f64(now.get_time() - DAY_MS));
    if same_day(&d, &y) { return "yesterday".into(); }
    if now.get_time() - d.get_time() < 6.0 * DAY_MS { return ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][d.get_day() as usize].into(); }
    format!("{} {}", d.get_date(), ui::MONTHS[d.get_month() as usize])
}
fn first_name(n: &str) -> String { n.split(' ').next().unwrap_or(n).to_string() }
/// "Tom edited 4 min ago" (within the hour) · "You · yesterday" · "Sarah · Mon".
fn edited_line(by_id: &str, by_name: &str, at: &str, me: &str) -> String {
    let w = when(at);
    let who = if by_id == me { "You".to_string() } else { first_name(by_name) };
    if w.contains("min ago") || w == "just now" { format!("{who} edited {w}") } else { format!("{who} · {w}") }
}

// ───────────── Small pieces ─────────────

/// An emoji, or "lucide:notebook" for folder-like pages.
fn page_icon(icon: &str, class: &str, size: u32) -> AnyView {
    if icon == "lucide:notebook" {
        view! { <span class="contents"><Svg html=fill(fi::NOTEBOOK, &format!("shrink-0 text-subtle {class}")).replace("<svg ", &format!(r#"<svg style="width:{size}px;height:{size}px" "#)) /></span> }.into_any()
    } else {
        view! { <span aria-hidden="true" class=format!("shrink-0 leading-[1.5] {class}")>{icon.to_string()}</span> }.into_any()
    }
}

const EMPTY_PRIMARY: &str = "inline-flex items-center justify-center h-control px-4 rounded-full bg-brand text-white text-xs leading-[1.3] font-medium hover:bg-brand-600";
const EMPTY_GHOST: &str = "inline-flex items-center justify-center h-control px-4 rounded-full text-brand-text text-xs leading-[1.3] font-medium hover:bg-surface-2";

fn empty_state(icon: &'static str, title: &'static str, body: &'static str, primary: Option<AnyView>, secondary: Option<AnyView>) -> impl IntoView {
    let has = primary.is_some() || secondary.is_some();
    view! {
        <section class="card px-6 pt-5 pb-6 flex flex-col gap-3">
            <div class="flex flex-col items-center gap-2.5 pt-6 pb-2 text-center">
                <span class="size-14 rounded-full bg-brand-subtle grid place-items-center"><Svg html=lucide(icon, "size-6 text-brand-text") /></span>
                <h3 class="text-base leading-[1.4] font-semibold text-fg">{title}</h3>
                <p class="text-xs leading-[1.5] text-muted max-w-[420px]">{body}</p>
                {has.then(|| view! { <div class="flex flex-wrap justify-center gap-2">{primary}{secondary}</div> })}
            </div>
        </section>
    }
}

fn no_access(title: &'static str, body: &'static str, href: &'static str, label: &'static str) -> impl IntoView {
    view! {
        <div class="px-6 lg:px-16 py-12">
            <div class="card px-6 pt-9 pb-6 flex flex-col items-center gap-2.5 text-center">
                <Svg html=lucide(lucide::LOCK, "size-7 text-subtle") />
                <p class="text-base font-semibold leading-[1.4] text-fg">{title}</p>
                <p class="text-xs leading-[1.5] text-muted max-w-md">{body}</p>
                <A href=href attr:class=EMPTY_GHOST>{label}</A>
            </div>
        </div>
    }
}

fn load_error(msg: String) -> impl IntoView {
    view! { <div class="px-6 lg:px-16 py-12"><div class="card p-6 text-sm text-muted" role="alert">{msg}</div></div> }
}
fn loading() -> impl IntoView {
    view! { <div class="px-6 lg:px-16 py-12" aria-busy="true"><div class="h-8 w-48 rounded bg-surface-2 animate-pulse"></div></div> }
}

/// The page frame of the secondary screens (NotesPages.tsx Shell).
fn frame(title: &'static str, sub: &'static str, actions: Option<AnyView>, body: AnyView) -> impl IntoView {
    view! {
        <div class="flex flex-col gap-8 px-6 lg:px-16 py-12">
            <header class="flex flex-wrap items-end gap-3">
                <div class="flex-1 min-w-0">
                    <h1 class="text-[32px] leading-[1.2] font-bold tracking-[-0.32px] text-fg">{title}</h1>
                    <p class="mt-1 text-sm leading-[1.5] text-muted">{sub}</p>
                </div>
                {actions}
            </header>
            {body}
        </div>
    }
}

// ───────────── Layout and sidebar ─────────────

const ROW: &str = "group flex w-full items-center gap-1.5 px-2 py-[5px] rounded text-xs leading-[1.5] text-muted hover:bg-surface-2 hover:text-fg text-left";
const NAV_ON: &str = "group flex w-full items-center gap-1.5 px-2 rounded text-xs hover:bg-surface-2 hover:text-fg text-left bg-surface-2 text-fg font-medium leading-[1.3] py-1.5";
const ROW_ON: &str = "group flex w-full items-center gap-1.5 px-2 py-[5px] rounded text-xs leading-[1.5] hover:bg-surface-2 hover:text-fg text-left bg-surface-2 text-fg";
const ICO: &str = "size-3.5 shrink-0 text-subtle";
const OPEN_KEY: &str = "omx:notes:open";

fn spacer() -> impl IntoView { view! { <span aria-hidden="true" class="size-2.5 shrink-0"></span> } }

#[component]
pub fn Layout() -> impl IntoView {
    let navigate = use_navigate();
    let c = Ctx {
        side: RwSignal::new(None), tick: RwSignal::new(0), search: RwSignal::new(false), new_space: RwSignal::new(false), t: ui::toasts(),
        nav: StoredValue::new_local(Rc::new(move |p: &str| navigate(p, Default::default())) as Rc<dyn Fn(&str)>),
    };
    provide_context(c);
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        c.tick.get();
        let n = seq.get_value() + 1;
        seq.set_value(n);
        spawn_local(async move {
            if let Ok(v) = api::get::<Value>("/api/notes/sidebar").await { if seq.try_get_value() == Some(n) { c.side.try_set(Some(v)); } }
        });
    });
    let keys = window_event_listener(leptos::ev::keydown, move |e| {
        if (e.meta_key() || e.ctrl_key()) && e.key().to_lowercase() == "p" { e.prevent_default(); c.search.set(true); }
    });
    on_cleanup(move || keys.remove());
    view! {
        <div class="flex h-full min-h-0">
            <Sidebar />
            <div class="flex-1 min-w-0 h-full overflow-y-auto relative"><Outlet /></div>
            <Show when=move || c.search.get()><SearchDialog /></Show>
            <Show when=move || c.new_space.get()><SpaceModal edit=None close=Callback::new(move |_| c.new_space.set(false)) /></Show>
        </div>
    }
}

/// window.localStorage, reached through Reflect (it can throw in private windows).
fn storage_call(method: &str, args: &[&str]) -> JsValue {
    let st = js_get(&window().into(), "localStorage");
    let Ok(f) = js_get(&st, method).dyn_into::<js_sys::Function>() else { return JsValue::UNDEFINED };
    let a = js_sys::Array::new();
    for x in args { a.push(&JsValue::from_str(x)); }
    f.apply(&st, &a).unwrap_or(JsValue::UNDEFINED)
}
fn saved_open() -> Option<Vec<String>> {
    serde_json::from_str::<Vec<String>>(&storage_call("getItem", &[OPEN_KEY]).as_string()?).ok()
}
fn save_open(set: &HashSet<String>) {
    storage_call("setItem", &[OPEN_KEY, &serde_json::to_string(&set.iter().collect::<Vec<_>>()).unwrap_or_default()]);
}

#[component]
fn Sidebar() -> impl IntoView {
    let c = ctx();
    let loc = use_location();
    let path = Memo::new(move |_| loc.pathname.get());
    let open = RwSignal::new(HashSet::<String>::new());
    // Expanded nodes: remembered per browser; the current page's ancestors are always open.
    Effect::new(move |_| {
        let p = path.get();
        let Some(side) = c.side.get() else { return };
        let spaces = arr(&side, "spaces");
        let mut set: HashSet<String> = match saved_open().filter(|v| !v.is_empty()) {
            Some(v) => v.into_iter().collect(),
            None => {
                let mut v = vec![];
                if let Some(f) = spaces.first() { v.push(s(f, "id")); if let Some(pg) = arr(f, "pages").first() { v.push(s(pg, "id")); } }
                if let Some(l) = spaces.last() { v.push(s(l, "id")); }
                v.into_iter().collect()
            }
        };
        if let Some(id) = p.strip_prefix("/notes/p/") {
            fn walk(nodes: &[Value], trail: &mut Vec<String>, id: &str, set: &mut HashSet<String>) -> bool {
                for n in nodes {
                    if n["id"] == id { set.extend(trail.iter().cloned()); return true; }
                    trail.push(s(n, "id"));
                    if walk(&arr(n, "children"), trail, id, set) { return true; }
                    trail.pop();
                }
                false
            }
            for sp in &spaces { if walk(&arr(sp, "pages"), &mut vec![s(sp, "id")], id, &mut set) { break; } }
        }
        open.set(set);
    });
    let toggle = Callback::new(move |id: String| open.update(|o| { if !o.remove(&id) { o.insert(id); } save_open(o); }));
    let nav = move |href: &'static str, label: &'static str, icon: (&'static str, &'static str), right: Option<AnyView>| view! {
        <A href=href attr:class=move || if path.get() == href { NAV_ON } else { ROW }>
            {spacer()}<Svg html=fill(icon, ICO) />
            <span class="flex-1 truncate">{label}</span>
            {right}
        </A>
    };
    view! {
        <aside aria-label="Notes" class="hidden md:flex w-[264px] shrink-0 flex-col gap-0.5 h-full overflow-y-auto bg-surface border-r border-line px-2.5 py-3.5">
            <div class="flex items-center gap-2 px-2 pb-2">
                <Svg html=fill(fi::NOTEBOOK, "size-4 text-brand-text shrink-0") />
                <span class="flex-1 text-xs leading-[1.3] font-medium text-fg">"Omnexiar Notes"</span>
                <button type="button" on:click=move |_| new_page(c, json!({})) aria-label="New page" title="New page"
                    class="grid place-items-center size-6 -m-1 rounded hover:bg-surface-2"><Svg html=fill(fi::PENCIL, "size-3.5 text-subtle") /></button>
            </div>
            <button type="button" on:click=move |_| c.search.set(true) class="group flex w-full items-center gap-1.5 px-2 py-[13px] rounded text-xs leading-[1.5] text-muted hover:bg-surface-2 hover:text-fg text-left">
                {spacer()}<Svg html=fill(fi::SEARCH, ICO) /><span class="flex-1">"Search"</span><kbd class="font-sans text-faint">"⌘P"</kbd>
            </button>
            {move || {
                let n = c.side.get().map(|v| v["updates"].as_i64().unwrap_or(0)).unwrap_or(0);
                nav("/notes/updates", "Updates", fi::BELL, (n > 0).then(|| view! { <span class="text-faint" aria-label=format!("{n} new")>{n}</span> }.into_any()))
            }}
            {nav("/notes", "Notes home", fi::GRID, None)}
            {move || c.side.get().map(|side| {
                let favs = arr(&side, "favorites");
                let spaces = arr(&side, "spaces");
                let private = arr(&side, "private");
                view! {
                    {(!favs.is_empty()).then(|| view! {
                        <h2 class="px-2 pt-3.5 pb-1 eyebrow">"Favorites"</h2>
                        {favs.into_iter().map(|f| {
                            let href = s(&f, "href");
                            let h2 = href.clone();
                            view! {
                                <A href=href attr:class=move || if path.get() == h2 { ROW_ON } else { ROW }>
                                    {spacer()}{page_icon(&s(&f, "icon"), "text-xs text-fg", 14)}<span class="flex-1 truncate">{s(&f, "title")}</span>
                                </A>
                            }
                        }).collect_view()}
                    })}
                    <div class="flex items-center gap-1.5 px-2 pt-3.5 pb-1">
                        <h2 class="flex-1 eyebrow">"Spaces"</h2>
                        <button type="button" on:click=move |_| c.new_space.set(true) aria-label="New space" title="New space"
                            class="relative grid place-items-center size-6 rounded hover:bg-surface-2 before:absolute before:-inset-1 before:content-['']"><Svg html=fill(fi::PLUS_CIRCLE, "size-3 text-subtle") /></button>
                    </div>
                    <ul role="tree" aria-label="Spaces" class="flex flex-col gap-0.5">
                        {spaces.into_iter().map(|sp| space_row(sp, path, open, toggle)).collect_view()}
                    </ul>
                    <div class="flex items-center gap-1.5 px-2 pt-3.5 pb-1">
                        <h2 class="flex-1 eyebrow">"Private"</h2>
                        <button type="button" on:click=move |_| new_page(c, json!({ "private": true })) aria-label="New private page" title="New private page"
                            class="relative grid place-items-center size-6 rounded hover:bg-surface-2 before:absolute before:-inset-1 before:content-['']"><Svg html=fill(fi::PLUS_CIRCLE, "size-3 text-subtle") /></button>
                    </div>
                    {if private.is_empty() {
                        view! { <p class="px-2 py-[5px] text-xs leading-[1.5] text-faint">"Pages only you can see"</p> }.into_any()
                    } else {
                        view! { <ul role="tree" aria-label="Private pages">{tree_view(private, 0, true, path, open, toggle)}</ul> }.into_any()
                    }}
                }
            })}
            <div class="flex-1 min-h-4"></div>
            {nav("/notes/templates", "Templates", fi::COPY, None)}
            {nav("/notes/trash", "Trash", fi::TRASH, None)}
        </aside>
    }
}

fn caret(open: bool) -> String { fill(if open { fi::CARET_DOWN } else { fi::CARET_RIGHT }, "size-2.5 text-subtle") }

fn space_row(sp: Value, path: Memo<String>, open: RwSignal<HashSet<String>>, toggle: Callback<String>) -> impl IntoView {
    let c = ctx();
    let id = s(&sp, "id");
    let name = s(&sp, "name");
    let level = s(&sp, "level");
    let can_add = level == "EDIT" || level == "FULL";
    let pages = arr(&sp, "pages");
    let has = !pages.is_empty();
    let href = format!("/notes/s/{id}");
    let (i1, i2, i3, h1) = (id.clone(), id.clone(), id.clone(), href.clone());
    let is_open = move || open.get().contains(&i1);
    let label = sp["label"].as_str().map(str::to_string);
    let n2 = name.clone();
    let n_show = name.clone();
    view! {
        <li role="treeitem" aria-expanded=move || has.then(|| is_open().to_string())>
            <div class=move || format!("{} relative", if path.get() == h1 { ROW_ON } else { ROW })>
                <button type="button" on:click=move |_| toggle.run(i2.clone()) aria-label=move || format!("{} {}", if open.get().contains(&i3) { "Collapse" } else { "Expand" }, n2)
                    class="grid place-items-center size-2.5 shrink-0 before:absolute before:inset-y-0 before:left-0 before:w-6">
                    {let i = id.clone(); move || view! { <Svg html=caret(open.get().contains(&i)) /> }}
                </button>
                <A href=href attr:class="flex flex-1 min-w-0 items-center gap-1.5 after:absolute after:inset-0">
                    {page_icon(&s(&sp, "icon"), "text-xs text-fg", 14)}
                    <span class="truncate flex-1">{n_show}</span>
                    {label.map(|l| view! { <span class="shrink-0 text-faint group-hover:hidden">{l}</span> })}
                </A>
                {can_add.then(|| { let id = id.clone(); let name = name.clone(); view! {
                    <button type="button" on:click=move |_| new_page(c, json!({ "spaceId": id })) aria-label=format!("Add a page to {name}")
                        class="relative z-10 hidden group-hover:grid group-focus-within:grid place-items-center size-4 rounded hover:bg-hover before:absolute before:-inset-1 before:content-['']"><Svg html=fill(fi::PLUS_CIRCLE, "size-3 text-subtle") /></button>
                }})}
            </div>
            {let id = id.clone(); move || open.get().contains(&id).then(|| tree_view(pages.clone(), 1, can_add, path, open, toggle))}
        </li>
    }
}

fn tree_view(nodes: Vec<Value>, depth: u32, can_add: bool, path: Memo<String>, open: RwSignal<HashSet<String>>, toggle: Callback<String>) -> AnyView {
    let c = ctx();
    view! {
        <ul role="group" class="flex flex-col gap-0.5">
            {nodes.into_iter().map(|n| {
                let id = s(&n, "id");
                let title = s(&n, "title");
                let icon = s(&n, "icon");
                let kids = arr(&n, "children");
                let has = !kids.is_empty();
                let href = format!("/notes/p/{id}");
                let (h1, h2) = (href.clone(), href.clone());
                let (i1, i2, i3, i4) = (id.clone(), id.clone(), id.clone(), id.clone());
                let t2 = title.clone();
                let t_show = title.clone();
                view! {
                    <li role="treeitem" aria-expanded=move || has.then(|| open.get().contains(&i1).to_string()) aria-selected=move || (path.get() == h1).to_string()>
                        <div class=move || format!("{} relative", if path.get() == h2 { ROW_ON } else { ROW }) style=format!("padding-left:{}px", 8 + depth * 16)>
                            {if has { view! {
                                <button type="button" on:click=move |_| toggle.run(i2.clone()) aria-label=move || format!("{} {}", if open.get().contains(&i3) { "Collapse" } else { "Expand" }, t2)
                                    class="grid place-items-center size-2.5 shrink-0 before:absolute before:inset-y-0 before:left-0 before:w-6">
                                    {move || view! { <Svg html=caret(open.get().contains(&i4)) /> }}
                                </button>
                            }.into_any() } else { spacer().into_any() }}
                            <A href=href attr:class="flex flex-1 min-w-0 items-center gap-1.5 after:absolute after:inset-0">
                                {page_icon(&icon, if icon.starts_with("lucide:") { "" } else { "text-xs text-fg" }, 14)}
                                <span class="truncate">{t_show}</span>
                            </A>
                            {can_add.then(|| { let id = id.clone(); let title = title.clone(); view! {
                                <button type="button" on:click=move |_| new_page(c, json!({ "parentId": id })) aria-label=format!("Add a page inside {title}")
                                    class="relative z-10 opacity-0 group-hover:opacity-100 focus-visible:opacity-100 grid place-items-center size-4 rounded hover:bg-hover before:absolute before:-inset-1 before:content-['']">
                                    <Svg html=fill(fi::PLUS_CIRCLE, "size-3 text-subtle") />
                                </button>
                            }})}
                        </div>
                        {let id = id.clone(); move || (has && open.get().contains(&id)).then(|| tree_view(kids.clone(), depth + 1, can_add, path, open, toggle))}
                    </li>
                }
            }).collect_view()}
        </ul>
    }.into_any()
}

// ───────────── Search ─────────────

fn use_search(q: Signal<String>) -> (RwSignal<Vec<Value>>, RwSignal<bool>) {
    let hits = RwSignal::new(Vec::<Value>::new());
    let busy = RwSignal::new(false);
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        let term = q.get().trim().to_string();
        let n = seq.get_value() + 1;
        seq.set_value(n);
        if term.is_empty() { hits.set(vec![]); busy.set(false); return; }
        busy.set(true);
        set_timeout(move || {
            if seq.try_get_value() != Some(n) { return; }
            spawn_local(async move {
                let r = api::get::<Value>(&format!("/api/notes/search?q={}", enc(&term))).await;
                if seq.try_get_value() != Some(n) { return; }
                hits.try_set(r.map(|v| arr(&v, "hits")).unwrap_or_default());
                busy.try_set(false);
            });
        }, std::time::Duration::from_millis(160));
    });
    (hits, busy)
}

fn search_results(hits: RwSignal<Vec<Value>>, active: RwSignal<usize>, q: Signal<String>, busy: RwSignal<bool>, pick: Callback<String>) -> impl IntoView {
    move || {
        let term = q.get().trim().to_string();
        if term.is_empty() { return ().into_any(); }
        let list = hits.get();
        if list.is_empty() {
            return view! { <p class="px-3 py-6 text-center text-xs leading-[1.5] text-muted" role="status">{if busy.get() { "Searching…".to_string() } else { format!("No pages match “{term}”.") }}</p> }.into_any();
        }
        view! {
            <ul role="listbox" aria-label="Pages" class="flex flex-col gap-0.5">
                {list.into_iter().enumerate().map(|(i, h)| {
                    let id = s(&h, "id");
                    let sub = match h["snippet"].as_str() { Some(sn) => format!("{} · {sn}", s(&h, "path")), None => s(&h, "path") };
                    view! {
                        <li role="option" aria-selected=move || (active.get() == i).to_string()>
                            <button type="button" on:click=move |_| pick.run(id.clone())
                                class=move || format!("w-full flex items-start gap-2.5 rounded px-2 py-2 text-left min-h-11 {}", if active.get() == i { "bg-brand-subtle" } else { "hover:bg-surface-2" })>
                                {page_icon(&s(&h, "icon"), "text-sm mt-0.5", 16)}
                                <span class="min-w-0 flex-1">
                                    <span class="block text-sm leading-[1.5] text-fg truncate">{s(&h, "title")}</span>
                                    <span class="block text-xs leading-[1.5] text-faint truncate">{sub}</span>
                                </span>
                            </button>
                        </li>
                    }
                }).collect_view()}
            </ul>
        }.into_any()
    }
}

#[component]
fn SearchDialog() -> impl IntoView {
    let c = ctx();
    let q = RwSignal::new(String::new());
    let active = RwSignal::new(0usize);
    let (hits, busy) = use_search(q.into());
    Effect::new(move |_| { hits.track(); active.set(0); });
    let close = Callback::new(move |_| c.search.set(false));
    let pick = Callback::new(move |id: String| { c.search.set(false); c.go(&format!("/notes/p/{id}")); });
    let input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| if let Some(el) = input.get() { let _ = el.focus(); });
    view! {
        <Modal title="Search pages".to_string() size="lg" close=close>
            <div class="flex items-center gap-2.5 input focus-within:border-focus">
                <Svg html=lucide(lucide::SEARCH, "size-4 text-subtle shrink-0") />
                <input node_ref=input prop:value=q on:input=move |e| q.set(event_target_value(&e)) placeholder="Search titles and page text…" aria-label="Search pages"
                    class="flex-1 bg-transparent !outline-none !ring-0 !shadow-none border-0 p-0 text-sm"
                    on:keydown=move |e| {
                        let n = hits.get_untracked().len();
                        match e.key().as_str() {
                            "ArrowDown" => { e.prevent_default(); active.update(|a| *a = (*a + 1).min(n.saturating_sub(1))); }
                            "ArrowUp" => { e.prevent_default(); active.update(|a| *a = a.saturating_sub(1)); }
                            "Enter" => if let Some(h) = hits.get_untracked().get(active.get_untracked()) { e.prevent_default(); pick.run(s(h, "id")); },
                            _ => {}
                        }
                    } />
            </div>
            <div class="mt-3 max-h-[50vh] overflow-y-auto">{search_results(hits, active, q.into(), busy, pick)}</div>
        </Modal>
    }
}

// ───────────── Home ─────────────

const CARD: &str = "card flex flex-col gap-2 p-4 min-w-0 text-left hover:border-line-strong transition-colors";
const COMMANDS: [(&str, &str, &str, &str); 6] = [
    ("new", "New page", "A blank page in Private", lucide::PLUS),
    ("import", "Import", "Markdown or text file", lc::FILE_UP),
    ("templates", "Templates", "Spec, runbook, ADR…", lucide::COPY),
    ("updates", "Updates", "Edits and comments on your pages", lc::BELL),
    ("trash", "Trash", "Restore pages for 30 days", lucide::TRASH),
    ("search", "Search", "⌘P", lucide::SEARCH),
];

fn template_grid(templates: Vec<Value>, pick: Callback<Value>) -> impl IntoView {
    view! {
        <div class="grid grid-cols-2 md:grid-cols-3 xl:grid-cols-6 row-stretch gap-4">
            {templates.into_iter().map(|t| { let t2 = t.clone(); view! {
                <button type="button" on:click=move |_| pick.run(t2.clone()) class=CARD>
                    <span class="text-xl leading-[1.3] font-semibold" aria-hidden="true">{s(&t, "icon")}</span>
                    <span class="text-sm leading-[1.5] font-semibold text-fg">{s(&t, "name")}</span>
                    <span class="text-xs leading-[1.5] text-faint">{s(&t, "desc")}</span>
                </button>
            }}).collect_view()}
        </div>
    }
}

#[component]
pub fn Home() -> impl IntoView {
    document().set_title("Notes");
    let c = ctx();
    let (data, err) = loader(c, || Some("/api/notes/home".into()));
    let q = RwSignal::new(String::new());
    let active = RwSignal::new(0usize);
    let tpl = RwSignal::new(None::<Value>);
    let importing = RwSignal::new(false);
    let sq = Signal::derive(move || { let v = q.get(); if v.starts_with('/') { String::new() } else { v } });
    let (hits, busy) = use_search(sq);
    // ⌘K → "New page" lands here with ?new=1.
    if use_query_map().with_untracked(|m| m.get("new")).as_deref() == Some("1") { new_page(c, json!({})); }
    let cmds = Memo::new(move |_| {
        let v = q.get();
        match v.strip_prefix('/') { Some(rest) => { let r = rest.trim().to_lowercase(); COMMANDS.iter().filter(|c| c.1.to_lowercase().contains(&r)).map(|c| c.0).collect::<Vec<_>>() } None => vec![] }
    });
    Effect::new(move |_| { q.track(); hits.track(); active.set(0); });
    let run_cmd = Callback::new(move |id: &'static str| {
        q.set(String::new());
        match id {
            "new" => new_page(c, json!({})),
            "import" => importing.set(true),
            "search" => c.search.set(true),
            _ => c.go(&format!("/notes/{id}")),
        }
    });
    let pick = Callback::new(move |id: String| c.go(&format!("/notes/p/{id}")));
    view! {
        <div class="flex flex-col gap-8 px-6 lg:px-16 py-12 min-h-full">
            <header class="flex flex-wrap items-end gap-3">
                <div class="flex-1 min-w-0">
                    <h1 class="text-[32px] leading-[1.2] font-bold tracking-[-0.32px] text-fg">"Notes"</h1>
                    <p class="mt-1 text-sm leading-[1.5] text-muted">"Specs, runbooks and project docs — written together, linked to your boards."</p>
                </div>
                <button type="button" class="btn-secondary btn-sm" on:click=move |_| importing.set(true)>"Import"</button>
                <button type="button" class="btn-primary btn-sm" on:click=move |_| new_page(c, json!({}))>"+ New page"</button>
            </header>
            <div class="relative">
                <input prop:value=q on:input=move |e| q.set(event_target_value(&e)) class="input" aria-label="Search all pages, or type / for commands"
                    placeholder="Search all pages, or type / for commands" role="combobox" aria-expanded=move || (!q.get().is_empty()).to_string() aria-controls="notes-home-results"
                    on:keydown=move |e| {
                        let slash = q.get_untracked().starts_with('/');
                        let n = if slash { cmds.get_untracked().len() } else { hits.get_untracked().len() };
                        match e.key().as_str() {
                            "ArrowDown" => { e.prevent_default(); active.update(|a| *a = (*a + 1).min(n.saturating_sub(1))); }
                            "ArrowUp" => { e.prevent_default(); active.update(|a| *a = a.saturating_sub(1)); }
                            "Escape" => q.set(String::new()),
                            "Enter" => {
                                e.prevent_default();
                                if slash { if let Some(id) = cmds.get_untracked().get(active.get_untracked()) { run_cmd.run(id); } }
                                else if let Some(h) = hits.get_untracked().get(active.get_untracked()) { pick.run(s(h, "id")); }
                            }
                            _ => {}
                        }
                    } />
                {move || (!q.get().is_empty()).then(|| view! {
                    <div id="notes-home-results" class="absolute z-30 left-0 right-0 top-full mt-2 rounded-xl border border-line-strong bg-surface-2 p-1.5 shadow-elev-2 max-h-[60vh] overflow-y-auto">
                        {move || if q.get().starts_with('/') {
                            let list = cmds.get();
                            view! {
                                <ul role="listbox" aria-label="Commands">
                                    {if list.is_empty() { view! { <li class="px-3 py-4 text-xs text-muted">"No command matches."</li> }.into_any() } else {
                                        list.into_iter().enumerate().map(|(i, id)| {
                                            let (_, label, hint, icon) = *COMMANDS.iter().find(|c| c.0 == id).unwrap();
                                            view! {
                                                <li role="option" aria-selected=move || (active.get() == i).to_string()>
                                                    <button type="button" on:click=move |_| run_cmd.run(id)
                                                        class=move || format!("w-full flex items-center gap-2.5 rounded px-2 py-[7px] text-left {}", if active.get() == i { "bg-brand-subtle" } else { "hover:bg-hover" })>
                                                        <span class="size-8 grid place-items-center rounded bg-surface border border-line shrink-0"><Svg html=lucide(icon, "size-4 text-subtle") /></span>
                                                        <span class="text-xs leading-[1.5]"><span class="block text-fg">{label}</span><span class="block text-faint">{hint}</span></span>
                                                    </button>
                                                </li>
                                            }
                                        }).collect_view().into_any()
                                    }}
                                </ul>
                            }.into_any()
                        } else { search_results(hits, active, q.into(), busy, pick).into_any() }}
                    </div>
                })}
            </div>
            {move || match (data.get(), err.get()) {
                (_, Some(e)) => view! { <div class="card p-6 text-sm text-muted" role="alert">{e}</div> }.into_any(),
                (None, _) => view! { <div class="h-40 rounded-xl bg-surface animate-pulse" aria-busy="true"></div> }.into_any(),
                (Some(h), _) => home_body(h, tpl).into_any(),
            }}
            {move || tpl.get().map(|t| view! { <UseTemplate template=t spaces=data.get_untracked().map(|d| arr(&d, "editableSpaces")).unwrap_or_default() close=Callback::new(move |_| tpl.set(None)) /> })}
            {move || importing.get().then(|| view! { <ImportModal spaces=data.get_untracked().map(|d| arr(&d, "editableSpaces")).unwrap_or_default() close=Callback::new(move |_| importing.set(false)) /> })}
        </div>
    }
}

fn home_body(h: Value, tpl: RwSignal<Option<Value>>) -> impl IntoView {
    let c = ctx();
    if !b(&h, "hasPages") {
        return empty_state(lc::NOTEBOOK, "Write your first page", "Specs, runbooks and meeting notes, linked to your boards.",
            Some(view! { <button type="button" class=EMPTY_PRIMARY on:click=move |_| new_page(c, json!({}))>"New page"</button> }.into_any()),
            Some(view! { <A href="/notes/templates" attr:class=EMPTY_GHOST>"Start from a template"</A> }.into_any())).into_any();
    }
    let me = s(&h, "meId");
    let recent = arr(&h, "recent");
    let spaces = arr(&h, "spaces");
    view! {
        {(!recent.is_empty()).then(|| view! {
            <section class="flex flex-col gap-3" aria-labelledby="nh-recent">
                <h2 id="nh-recent" class="text-base leading-[1.4] font-semibold text-fg">"Recently visited"</h2>
                <div class="grid grid-cols-2 xl:grid-cols-4 gap-4">
                    {recent.into_iter().map(|r| { let me = me.clone(); view! {
                        <A href=format!("/notes/p/{}", s(&r, "id")) attr:class=CARD>
                            {page_icon(&s(&r, "icon"), "text-xl leading-[1.3] font-semibold", 20)}
                            <span class="text-sm leading-[1.5] font-semibold text-fg">{s(&r, "title")}</span>
                            <span class="text-xs leading-[1.5] text-faint">{s(&r, "path")}</span>
                            <span class="flex items-center gap-1.5">
                                {arr(&r, "people").into_iter().map(|p| view! { <Avatar name=s(&p, "name") size=24 /> }).collect_view()}
                                <span class="text-xs leading-[1.5] text-faint">{edited_line(&s(&r, "byId"), &s(&r, "byName"), &s(&r, "at"), &me)}</span>
                            </span>
                        </A>
                    }}).collect_view()}
                </div>
            </section>
        })}
        {(!spaces.is_empty()).then(|| view! {
            <section class="flex flex-col gap-3" aria-labelledby="nh-spaces">
                <h2 id="nh-spaces" class="text-base leading-[1.4] font-semibold text-fg">"Spaces"</h2>
                <div class="grid grid-cols-2 xl:grid-cols-4 gap-4">
                    {spaces.into_iter().map(|sp| view! {
                        <A href=format!("/notes/s/{}", s(&sp, "id")) attr:class=CARD>
                            <span class="text-xl leading-[1.3] font-semibold" aria-hidden="true">{s(&sp, "icon")}</span>
                            <span class="text-sm leading-[1.5] font-semibold text-fg">{s(&sp, "name")}</span>
                            <span class="text-xs leading-[1.5] text-faint">{s(&sp, "meta")}</span>
                            <span class="flex flex-col gap-1.5">
                                <span class="flex items-center gap-1.5">{arr(&sp, "people").into_iter().map(|p| view! { <Avatar name=s(&p, "name") size=24 /> }).collect_view()}</span>
                                <span class="text-xs leading-[1.5] text-muted">{s(&sp, "access")}</span>
                            </span>
                        </A>
                    }).collect_view()}
                </div>
            </section>
        })}
        <section class="flex flex-col gap-3" aria-labelledby="nh-tpl">
            <h2 id="nh-tpl" class="text-base leading-[1.4] font-semibold text-fg">"Start from a template"</h2>
            {template_grid(arr(&h, "templates"), Callback::new(move |t| tpl.set(Some(t))))}
        </section>
    }.into_any()
}

#[component]
fn UseTemplate(template: Value, spaces: Vec<Value>, close: Callback<()>) -> impl IntoView {
    let c = ctx();
    let space = RwSignal::new(spaces.first().map(|x| s(x, "id")).unwrap_or_default());
    let key = s(&template, "key");
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let body = json!({ "spaceId": space.get_untracked(), "template": key });
        spawn_local(async move {
            if let Some(r) = call(c.t, "/api/notes/pages".into(), body).await { close.run(()); c.refresh(); c.go(&format!("/notes/p/{}", s(&r, "id"))); }
        });
    };
    view! {
        <Modal title=format!("New page from “{}”", s(&template, "name")) description=s(&template, "desc") close=close>
            <form class="flex flex-col gap-4" on:submit=submit>
                <div>
                    <label class="label" for="tpl-space">"Create in"</label>
                    <select id="tpl-space" class="input" prop:value=space on:change=move |e| space.set(event_target_value(&e))>
                        {spaces.into_iter().map(|x| view! { <option value=s(&x, "id")>{s(&x, "name")}</option> }).collect_view()}
                    </select>
                </div>
                <div class="flex justify-end gap-2">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary btn-sm">"Create page"</button>
                </div>
            </form>
        </Modal>
    }
}

#[component]
fn ImportModal(spaces: Vec<Value>, close: Callback<()>) -> impl IntoView {
    let c = ctx();
    let space = RwSignal::new(spaces.first().map(|x| s(x, "id")).unwrap_or_default());
    let has_file = RwSignal::new(false);
    let file = NodeRef::<leptos::html::Input>::new();
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let Some(input) = file.get_untracked() else { return };
        let input: JsValue = input.into();
        let f = js_sys::Reflect::get_u32(&js_get(&input, "files"), 0).unwrap_or(JsValue::UNDEFINED);
        if f.is_undefined() || f.is_null() { return; }
        if js_get(&f, "size").as_f64().unwrap_or(0.0) > 300_000.0 { c.t.error("That file is over 300 KB"); return; }
        let name = js_get(&f, "name").as_string().unwrap_or_default();
        let Ok(text_fn) = js_get(&f, "text").dyn_into::<js_sys::Function>() else { return };
        let Ok(promise) = text_fn.call0(&f).and_then(|p| p.dyn_into::<js_sys::Promise>()) else { return };
        let sid = space.get_untracked();
        let done = Closure::once_into_js(move |text: JsValue| {
            let body = json!({ "spaceId": sid, "filename": name, "text": text.as_string().unwrap_or_default() });
            spawn_local(async move {
                if let Some(r) = call(c.t, "/api/notes/import".into(), body).await {
                    c.t.success("Page imported");
                    close.run(());
                    c.refresh();
                    c.go(&format!("/notes/p/{}", s(&r, "id")));
                }
            });
        });
        if let Ok(then) = js_get(&promise, "then").dyn_into::<js_sys::Function>() { let _ = then.call1(&promise, &done); }
    };
    view! {
        <Modal title="Import a page".to_string() description="Markdown (.md) or text (.txt), up to 300 KB. Headings, lists, checklists, quotes, code and tables come across." close=close>
            <form class="flex flex-col gap-4" on:submit=submit>
                <div>
                    <label class="label" for="imp-file">"File"</label>
                    <input id="imp-file" node_ref=file type="file" accept=".md,.markdown,.txt,text/markdown,text/plain" required on:change=move |_| has_file.set(true)
                        class="block w-full text-sm text-muted file:mr-3 file:h-11 file:rounded-full file:border file:border-line file:bg-surface-2 file:px-4 file:text-xs file:font-medium file:text-fg" />
                </div>
                <div>
                    <label class="label" for="imp-space">"Import into"</label>
                    <select id="imp-space" class="input" prop:value=space on:change=move |e| space.set(event_target_value(&e))>
                        {spaces.into_iter().map(|x| view! { <option value=s(&x, "id")>{s(&x, "name")}</option> }).collect_view()}
                    </select>
                </div>
                <div class="flex justify-end gap-2">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary btn-sm" disabled=move || !has_file.get()>"Import"</button>
                </div>
            </form>
        </Modal>
    }
}

// ───────────── Templates ─────────────

#[component]
pub fn Templates() -> impl IntoView {
    document().set_title("Templates · Notes");
    let c = ctx();
    let (data, err) = loader(c, || Some("/api/notes/home".into()));
    let tpl = RwSignal::new(None::<Value>);
    let body = move || match (data.get(), err.get()) {
        (_, Some(e)) => view! { <div class="card p-6 text-sm text-muted" role="alert">{e}</div> }.into_any(),
        (None, _) => view! { <div class="h-40 rounded-xl bg-surface animate-pulse" aria-busy="true"></div> }.into_any(),
        (Some(h), _) => {
            let templates = arr(&h, "templates");
            view! {
                {template_grid(templates.clone(), Callback::new(move |t| tpl.set(Some(t))))}
                <section class="flex flex-col gap-3">
                    <h2 class="text-base leading-[1.4] font-semibold text-fg">"What’s inside"</h2>
                    <div class="grid md:grid-cols-2 xl:grid-cols-3 gap-4">
                        {templates.into_iter().map(|t| { let t2 = t.clone(); view! {
                            <div class="card p-4 flex flex-col gap-2">
                                <p class="text-sm leading-[1.5] font-semibold text-fg"><span aria-hidden="true" class="mr-2">{s(&t, "icon")}</span>{s(&t, "name")}</p>
                                <ul class="flex flex-wrap gap-1.5">{arr(&t, "outline").into_iter().map(|o| view! { <li class="tag-new">{o.as_str().unwrap_or_default().to_string()}</li> }).collect_view()}</ul>
                                <button type="button" on:click=move |_| tpl.set(Some(t2.clone())) class=format!("{EMPTY_GHOST} self-start -ml-4")>"Use template"</button>
                            </div>
                        }}).collect_view()}
                    </div>
                </section>
            }.into_any()
        }
    };
    view! {
        {frame("Templates", "Start a page with the right sections already in place.", None, view! { <div class="contents">{body}</div> }.into_any())}
        {move || tpl.get().map(|t| view! { <UseTemplate template=t spaces=data.get_untracked().map(|d| arr(&d, "editableSpaces")).unwrap_or_default() close=Callback::new(move |_| tpl.set(None)) /> })}
    }
}

// ───────────── Trash ─────────────

#[component]
pub fn Trash() -> impl IntoView {
    document().set_title("Trash · Notes");
    let c = ctx();
    let (data, err) = loader(c, || Some("/api/notes/trash".into()));
    let confirm = RwSignal::new(None::<(String, String)>);
    let restore = move |id: String| spawn_local(async move {
        if call(c.t, format!("/api/notes/pages/{id}/restore"), json!({})).await.is_some() { c.t.success("Page restored"); c.refresh(); c.go(&format!("/notes/p/{id}")); }
    });
    let body = move || match (data.get(), err.get()) {
        (_, Some(e)) => view! { <div class="card p-6 text-sm text-muted" role="alert">{e}</div> }.into_any(),
        (None, _) => view! { <div class="h-40 rounded-xl bg-surface animate-pulse" aria-busy="true"></div> }.into_any(),
        (Some(d), _) => {
            let rows = arr(&d, "rows");
            if rows.is_empty() {
                return empty_state(lucide::TRASH, "Trash is empty", "Pages you delete land here, with their subpages, for 30 days.",
                    Some(view! { <A href="/notes" attr:class=EMPTY_PRIMARY>"Back to Notes home"</A> }.into_any()), None).into_any();
            }
            view! {
                <ul class="card divide-y divide-line">
                    {rows.into_iter().map(|r| {
                        let id = s(&r, "id");
                        let title = s(&r, "title");
                        let days = r["daysLeft"].as_i64().unwrap_or(0);
                        let (i1, i2, t2) = (id.clone(), id.clone(), title.clone());
                        view! {
                            <li class="flex flex-wrap items-center gap-3 px-4 py-3">
                                {page_icon(&s(&r, "icon"), "text-xl", 20)}
                                <div class="flex-1 min-w-0">
                                    <p class="text-sm leading-[1.5] font-semibold text-fg truncate">{title.clone()}</p>
                                    <p class="text-xs leading-[1.5] text-faint">{format!("{} · deleted by {} {}", s(&r, "space"), s(&r, "deletedBy"), when(&s(&r, "deletedAt")))}</p>
                                </div>
                                <span class=if days <= 3 { "tag-delayed" } else { "tag-new" }>{format!("{days} {} left", if days == 1 { "day" } else { "days" })}</span>
                                <button type="button" class="btn-secondary btn-sm" on:click=move |_| restore(i1.clone())>"Restore"</button>
                                {b(&r, "canPurge").then(|| view! {
                                    <button type="button" class="btn-ghost btn-sm text-delayed" on:click=move |_| confirm.set(Some((i2.clone(), t2.clone())))>"Delete forever"</button>
                                })}
                            </li>
                        }
                    }).collect_view()}
                </ul>
            }.into_any()
        }
    };
    view! {
        {frame("Trash", "Deleted pages stay here for 30 days, then they’re removed for good.", None, view! { <div class="contents">{body}</div> }.into_any())}
        {move || confirm.get().map(|(id, title)| view! {
            <Confirm title=format!("Delete “{title}” forever?") body="The page, its subpages, history and comments are removed. This can’t be undone." confirm_label="Delete forever" danger=true
                on_cancel=Callback::new(move |_| confirm.set(None))
                on_confirm=Callback::new(move |_| { confirm.set(None); let id = id.clone(); spawn_local(async move {
                    if call(c.t, format!("/api/notes/pages/{id}/delete"), json!({})).await.is_some() { c.t.success("Deleted forever"); c.refresh(); }
                }); }) />
        })}
    }
}

// ───────────── Updates ─────────────

#[component]
pub fn Updates() -> impl IntoView {
    document().set_title("Updates · Notes");
    let c = ctx();
    let (data, err) = loader(c, || Some("/api/notes/updates".into()));
    // Seen once something new is on screen (markUpdatesSeen), which also clears the sidebar count.
    Effect::new(move |_| {
        let Some(d) = data.get() else { return };
        if arr(&d, "items").iter().any(|i| b(i, "unread")) {
            spawn_local(async move { if api::post::<Value, _>("/api/notes/updates/seen", &json!({})).await.is_ok() { c.refresh(); } });
        }
    });
    let body = move || match (data.get(), err.get()) {
        (_, Some(e)) => view! { <div class="card p-6 text-sm text-muted" role="alert">{e}</div> }.into_any(),
        (None, _) => view! { <div class="h-40 rounded-xl bg-surface animate-pulse" aria-busy="true"></div> }.into_any(),
        (Some(d), _) => {
            let items = arr(&d, "items");
            if items.is_empty() {
                return empty_state(lc::BELL, "You’re all caught up", "When teammates edit or comment on pages you can see, it shows up here.",
                    Some(view! { <A href="/notes" attr:class=EMPTY_PRIMARY>"Back to Notes home"</A> }.into_any()), None).into_any();
            }
            view! {
                <ul class="card divide-y divide-line">
                    {items.into_iter().map(|i| {
                        let comment = s(&i, "kind") == "comment";
                        let page = i["page"].clone();
                        view! {
                            <li>
                                <A href=format!("/notes/p/{}", s(&page, "id")) attr:class="flex items-start gap-3 px-4 py-3 hover:bg-surface-2">
                                    <Avatar name=s(&i["user"], "name") size=28 />
                                    <div class="flex-1 min-w-0 text-xs leading-[1.5]">
                                        <p class="text-fg">
                                            <span class="font-semibold">{s(&i["user"], "name")}</span>{format!(" {} ", if comment { "commented on".to_string() } else { s(&i, "text") })}
                                            <span class="font-semibold">{page_icon(&s(&page, "icon"), "inline mr-1", 12)}{s(&page, "title")}</span>
                                        </p>
                                        {comment.then(|| view! { <p class="text-muted truncate">{format!("“{}”", s(&i, "text"))}</p> })}
                                        <p class="text-faint">{when(&s(&i, "at"))}</p>
                                    </div>
                                    {b(&i, "unread").then(|| view! { <span class="mt-1.5 size-2 rounded-full bg-brand shrink-0" aria-label="New"></span> })}
                                </A>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            }.into_any()
        }
    };
    frame("Updates", "Edits and comments on pages you can see, from the last 30 days.", None, view! { <div class="contents">{body}</div> }.into_any())
}

// ───────────── Space ─────────────

const LEVELS: [(&str, &str, &str); 4] = [
    ("FULL", "Full access", "Edit and share with others"),
    ("EDIT", "Can edit", "Edit content, not sharing"),
    ("COMMENT", "Can comment", "Comment and suggest, no edits"),
    ("VIEW", "Can view", "Read only"),
];
fn level_label(l: &str) -> &'static str { LEVELS.iter().find(|x| x.0 == l).map(|x| x.1).unwrap_or("Can view") }

#[component]
pub fn SpaceView() -> impl IntoView {
    document().set_title("Space · Notes");
    let c = ctx();
    let params = use_params_map();
    let (data, err) = loader(c, move || params.with(|p| p.get("id")).map(|id| format!("/api/notes/spaces/{id}")));
    move || match (data.get(), err.get()) {
        (_, Some(e)) if e.contains("access") => no_access("You don’t have access to this space", "It may have been removed, or it’s restricted to specific people.", "/notes", "Back to Notes home").into_any(),
        (_, Some(e)) => load_error(e).into_any(),
        (None, _) => loading().into_any(),
        (Some(sp), _) => space_body(sp).into_any(),
    }
}

fn page_list(nodes: Vec<Value>, pages: std::sync::Arc<Vec<Value>>, depth: u32) -> AnyView {
    let open = RwSignal::new(HashSet::<String>::new());
    view! {
        <ul class=if depth == 0 { "card divide-y divide-line" } else { "" }>
            {nodes.into_iter().map(|n| {
                let id = s(&n, "id");
                let title = s(&n, "title");
                let p = pages.iter().find(|x| x["id"] == id.as_str()).cloned().unwrap_or(Value::Null);
                let kids = arr(&n, "children");
                let has = !kids.is_empty();
                let (i1, i2, i3, i4) = (id.clone(), id.clone(), id.clone(), id.clone());
                let t2 = title.clone();
                let pages = pages.clone();
                view! {
                    <li>
                        <div class="flex items-center gap-2 px-4 py-2.5 hover:bg-surface-2" style=format!("padding-left:{}px", 16 + depth * 24)>
                            {if has { view! {
                                <button type="button" aria-label=move || format!("{} {}", if open.get().contains(&i1) { "Collapse" } else { "Expand" }, t2)
                                    aria-expanded=move || open.get().contains(&i2).to_string() class="grid place-items-center size-6 -m-1"
                                    on:click=move |_| open.update(|o| { if !o.remove(&i3) { o.insert(i3.clone()); } })>
                                    {move || view! { <Svg html=lucide(if open.get().contains(&i4) { lucide::CHEVRON_DOWN } else { lucide::CHEVRON_RIGHT }, "size-3 text-subtle") /> }}
                                </button>
                            }.into_any() } else { view! { <span class="size-4"></span> }.into_any() }}
                            <A href=format!("/notes/p/{id}") attr:class="flex flex-1 min-w-0 items-center gap-2">
                                {page_icon(&s(&n, "icon"), "text-sm", 16)}
                                <span class="flex-1 truncate text-sm leading-[1.5] text-fg">{title.clone()}</span>
                                <span class="text-xs text-faint whitespace-nowrap">{format!("{} · {}", s(&p, "by"), when(&s(&p, "updatedAt")))}</span>
                            </A>
                        </div>
                        {let id = id.clone(); move || (has && open.get().contains(&id)).then(|| page_list(kids.clone(), pages.clone(), depth + 1))}
                    </li>
                }
            }).collect_view()}
        </ul>
    }.into_any()
}

fn space_body(sp: Value) -> impl IntoView {
    let c = ctx();
    let id = s(&sp, "id");
    let level = s(&sp, "level");
    let can_edit = level == "EDIT" || level == "FULL";
    let can_share = level == "FULL";
    let favorite = b(&sp, "favorite");
    let settings = RwSignal::new(false);
    let q = RwSignal::new(String::new());
    let cands = RwSignal::new(Vec::<Value>::new());
    let menu = RwSignal::new(None::<String>);
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        let term = q.get().trim().to_string();
        let n = seq.get_value() + 1;
        seq.set_value(n);
        if term.is_empty() { cands.set(vec![]); return; }
        set_timeout(move || {
            if seq.try_get_value() != Some(n) { return; }
            spawn_local(async move {
                let r = api::get::<Value>(&format!("/api/notes/people?q={}", enc(&term))).await;
                if seq.try_get_value() == Some(n) { cands.try_set(r.map(|v| arr(&v, "people")).unwrap_or_default()); }
            });
        }, std::time::Duration::from_millis(150));
    });
    let run = move |path: String, body: Value, msg: Option<String>| spawn_local(async move {
        if call(c.t, path, body).await.is_some() { if let Some(m) = msg { c.t.success(m); } c.refresh(); }
    });
    let access = s(&sp, "access");
    let access_text = match access.as_str() { "EDIT" => "Everyone in the workspace can edit", "VIEW" => "Everyone can view · people below can edit", _ => "Restricted · only the people below" };
    let board = sp["board"].clone();
    let board_client = board["client"].as_str().map(str::to_string);
    let description = s(&sp, "description");
    let pages = std::sync::Arc::new(arr(&sp, "pages"));
    let tree = arr(&sp, "tree");
    let owner = s(&sp, "ownerId");
    let me = s(&sp, "meId");
    let (i1, i2, i3, i4, i5, i6) = (id.clone(), id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
    let edit_space = sp.clone();
    let client_org = sp["clientOrgId"].as_str().map(str::to_string);
    let client_access = s(&sp, "clientAccess");
    view! {
        <div class="flex flex-col gap-8 px-6 lg:px-16 py-12">
            <header class="flex flex-wrap items-end gap-3">
                <div class="flex-1 min-w-0">
                    <p class="text-[32px] leading-[1.2]" aria-hidden="true">{s(&sp, "icon")}</p>
                    <h1 class="text-[32px] leading-[1.2] font-bold tracking-[-0.32px] text-fg">{s(&sp, "name")}</h1>
                    <p class="mt-1 text-sm leading-[1.5] text-muted">
                        {if !description.is_empty() { description.into_any() }
                         else if board.is_object() { view! { "Notes for " <A href=format!("/boards/{}", s(&board, "id")) attr:class="text-brand-text underline underline-offset-2">{s(&board, "name")}</A> }.into_any() }
                         else { "Company-wide space".into_any() }}
                    </p>
                </div>
                <button type="button" class="btn-secondary btn-sm" aria-pressed=favorite.to_string() on:click=move |_| run(format!("/api/notes/spaces/{i1}/favorite"), json!({}), None)>
                    <Svg html=lucide(lc::STAR, if favorite { "size-4 fill-warning text-warning" } else { "size-4" }) />{if favorite { "Favorited" } else { "Favorite" }}
                </button>
                {can_share.then(|| view! { <button type="button" class="btn-secondary btn-sm" on:click=move |_| settings.set(true)><Svg html=lucide(lucide::SETTINGS, "size-4") />"Settings"</button> })}
                {can_edit.then(|| view! { <button type="button" class="btn-primary btn-sm" on:click=move |_| new_page(c, json!({ "spaceId": i2.clone() }))>"+ New page"</button> })}
            </header>
            <div class="grid xl:grid-cols-[1fr_360px] gap-8 items-start">
                <section class="flex flex-col gap-3 min-w-0" aria-labelledby="sp-pages">
                    <h2 id="sp-pages" class="text-base leading-[1.4] font-semibold text-fg">"Pages "<span class="text-faint font-normal">{format!("· {}", pages.len())}</span></h2>
                    {if !tree.is_empty() { page_list(tree, pages.clone(), 0) } else {
                        empty_state(lc::NOTEBOOK, "Write your first page", "Specs, runbooks and meeting notes, linked to your boards.",
                            can_edit.then(|| view! { <button type="button" class=EMPTY_PRIMARY on:click=move |_| new_page(c, json!({ "spaceId": i3.clone() }))>"New page"</button> }.into_any()),
                            Some(view! { <A href="/notes/templates" attr:class=EMPTY_GHOST>"Start from a template"</A> }.into_any())).into_any()
                    }}
                </section>
                <section class="card p-6 flex flex-col gap-3" aria-labelledby="sp-access">
                    <h2 id="sp-access" class="eyebrow">"People with access"</h2>
                    <p class="flex items-center gap-2 text-xs leading-[1.5] text-muted"><Svg html=lucide(lucide::USERS, "size-4 text-subtle") />{access_text}</p>
                    {can_share.then(|| view! {
                        <div class="relative">
                            <input prop:value=q on:input=move |e| q.set(event_target_value(&e)) class="input" placeholder="Add people…" aria-label="Add people to this space" />
                            {move || { let list = cands.get(); (!list.is_empty()).then(|| view! {
                                <ul class="absolute left-0 right-0 top-full mt-1 z-10 rounded-xl border border-line-strong bg-surface-2 p-1.5 shadow-elev-2">
                                    {list.into_iter().map(|p| { let (pid, name, sid) = (s(&p, "id"), s(&p, "name"), i4.clone()); view! {
                                        <li><button type="button" class="w-full flex items-center gap-2.5 rounded px-2 py-1.5 min-h-11 text-left hover:bg-hover"
                                            on:click=move |_| { q.set(String::new()); run(format!("/api/notes/spaces/{sid}/member"), json!({ "userId": pid, "level": "EDIT" }), Some(format!("{name} can edit"))); }>
                                            <Avatar name=s(&p, "name") size=24 />
                                            <span class="text-xs"><span class="block text-fg">{s(&p, "name")}</span><span class="block text-faint">{s(&p, "email")}</span></span>
                                        </button></li>
                                    }}).collect_view()}
                                </ul>
                            })}}
                        </div>
                    })}
                    <ul class="flex flex-col gap-2.5">
                        {arr(&sp, "members").into_iter().map(|m| {
                            let uid = s(&m, "id");
                            let name = s(&m, "name");
                            let lvl = s(&m, "level");
                            let locked = !can_share || uid == owner;
                            let sub = m["title"].as_str().map(str::to_string).unwrap_or_else(|| s(&m, "email"));
                            let (u1, u2, sid) = (uid.clone(), uid.clone(), i5.clone());
                            view! {
                                <li class="flex items-center gap-2.5">
                                    <Avatar name=name.clone() size=32 />
                                    <span class="flex-1 min-w-0 text-xs leading-[1.5]">
                                        <span class="block text-fg truncate">{format!("{name}{}", if uid == me { " (you)" } else { "" })}</span>
                                        <span class="block text-faint truncate">{sub}</span>
                                    </span>
                                    <div class="relative">
                                        <button type="button" disabled=locked aria-haspopup="menu" aria-expanded=move || (menu.get().as_deref() == Some(u1.as_str())).to_string()
                                            on:click=move |_| menu.update(|x| *x = if x.as_deref() == Some(u2.as_str()) { None } else { Some(u2.clone()) })
                                            class="flex items-center gap-1 pl-2 pr-1.5 min-h-11 rounded text-xs text-muted hover:enabled:bg-hover disabled:cursor-default">
                                            {level_label(&lvl)}{(!locked).then(|| view! { <Svg html=lucide(lucide::CHEVRON_DOWN, "size-2.5") /> })}
                                        </button>
                                        {let uid = uid.clone(); move || (menu.get().as_deref() == Some(uid.as_str())).then(|| {
                                            let (sid, uid, name, lvl) = (sid.clone(), uid.clone(), name.clone(), lvl.clone());
                                            permission_menu(lvl, Callback::new(move |_| menu.set(None)), Callback::new(move |l: Option<String>| {
                                                menu.set(None);
                                                let msg = if l.is_none() { Some(format!("{name} removed")) } else { None };
                                                run(format!("/api/notes/spaces/{sid}/member"), json!({ "userId": uid, "level": l }), msg);
                                            }))
                                        })}
                                    </div>
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                    {match client_org {
                        Some(_) => view! {
                            <div class="flex flex-col gap-2 border-t border-line pt-3">
                                <div class="flex items-center gap-3 flex-wrap">
                                    <span class="text-xs leading-[1.5] text-fg font-medium">"Client"</span>
                                    <div class="seg" role="group" aria-label="Client access">
                                        {[("EDIT", "Can edit"), ("VIEW", "View only")].into_iter().map(|(v, l)| { let sid = i6.clone(); let on = client_access == v; view! {
                                            <button type="button" disabled=!can_share aria-pressed=on.to_string() class=if on { "seg-item seg-on" } else { "seg-item" }
                                                on:click=move |_| run(format!("/api/notes/spaces/{sid}/client-access"), json!({ "access": v }), None)>{l}</button>
                                        }}).collect_view()}
                                    </div>
                                </div>
                                <p class="text-xs leading-[1.5] text-faint">{format!("Shared with {}. Only owners can edit until you add people.", s(&sp, "clientOrgName"))}</p>
                            </div>
                        }.into_any(),
                        None => board_client.map(|client| { let sid = id.clone(); let on = b(&sp, "clientShared"); view! {
                            <label class="flex items-center gap-2.5 text-xs leading-[1.5] border-t border-line pt-3 min-h-11">
                                <input type="checkbox" class="size-4 accent-[#1268dc]" prop:checked=on disabled=!can_share
                                    on:change=move |e| run(format!("/api/notes/spaces/{sid}/client-shared"), json!({ "on": event_target_checked(&e) }), None) />
                                <span><span class="block text-fg">{format!("Share this space to the {client} portal")}</span><span class="block text-faint">"Client contacts can view — never edit."</span></span>
                            </label>
                        }.into_any() }).unwrap_or_else(|| ().into_any()),
                    }}
                    <p class="text-xs leading-[1.5] text-faint">"Workspace owners can always open every page."</p>
                </section>
            </div>
            {move || settings.get().then(|| view! { <SpaceModal edit=Some(edit_space.clone()) close=Callback::new(move |_| settings.set(false)) /> })}
        </div>
    }
}

/// The level menu (SharePopover.tsx PermissionMenu).
fn permission_menu(value: String, close: Callback<()>, pick: Callback<Option<String>>) -> impl IntoView {
    let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" { close.run(()) });
    on_cleanup(move || esc.remove());
    view! {
        <div class="fixed inset-0 z-30" on:click=move |_| close.run(())></div>
        <div role="menu" class="absolute right-0 top-full mt-1 z-40 w-[250px] flex flex-col gap-0.5 p-1.5 rounded-xl border border-line-strong bg-surface-2 shadow-elev-2">
            {LEVELS.into_iter().map(|(l, label, desc)| { let on = value == l; view! {
                <button type="button" role="menuitemradio" aria-checked=on.to_string() on:click=move |_| pick.run(Some(l.to_string())) class="flex items-center gap-2 rounded px-2.5 py-[7px] text-left hover:bg-hover">
                    <span class="flex-1 text-xs leading-[1.5]"><span class="block text-fg">{label}</span><span class="block text-faint">{desc}</span></span>
                    {on.then(|| view! { <Svg html=lucide(lucide::CHECK, "size-3.5 text-brand-text") /> })}
                </button>
            }}).collect_view()}
            <button type="button" role="menuitem" on:click=move |_| pick.run(None) class="rounded px-2.5 py-[7px] min-h-8 text-left text-xs leading-[1.5] text-delayed hover:bg-hover">"Remove"</button>
        </div>
    }
}

/// New space / space settings (NewSpaceModal.tsx).
#[component]
fn SpaceModal(edit: Option<Value>, close: Callback<()>) -> impl IntoView {
    let c = ctx();
    let e = edit.clone().unwrap_or(Value::Null);
    let name = RwSignal::new(s(&e, "name"));
    let icon = RwSignal::new(e["icon"].as_str().unwrap_or("📘").to_string());
    let description = RwSignal::new(s(&e, "description"));
    let board = RwSignal::new(e["board"]["id"].as_str().unwrap_or_default().to_string());
    let access = RwSignal::new(e["access"].as_str().unwrap_or("EDIT").to_string());
    let busy = RwSignal::new(false);
    let boards = c.side.get_untracked().map(|v| arr(&v, "boards")).unwrap_or_default();
    let edit_id = edit.as_ref().map(|v| s(v, "id"));
    let is_edit = edit_id.is_some();
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        busy.set(true);
        let ic = icon.get_untracked().trim().to_string();
        let body = json!({ "name": name.get_untracked(), "icon": if ic.is_empty() { "📘".to_string() } else { ic }, "description": description.get_untracked(), "boardId": board.get_untracked(), "access": access.get_untracked() });
        let edit_id = edit_id.clone();
        spawn_local(async move {
            let path = match &edit_id { Some(id) => format!("/api/notes/spaces/{id}"), None => "/api/notes/spaces".into() };
            let r = call(c.t, path, body).await;
            busy.try_set(false);
            if let Some(r) = r {
                c.t.success(if edit_id.is_some() { "Space updated" } else { "Space created" });
                close.run(());
                c.refresh();
                if edit_id.is_none() { c.go(&format!("/notes/s/{}", s(&r, "id"))); }
            }
        });
    };
    view! {
        <Modal title=if is_edit { "Space settings" } else { "New space" }.to_string() description="A space holds a board’s notes, or company-wide docs like the handbook." close=close>
            <form on:submit=submit class="flex flex-col gap-4">
                <div class="flex gap-2">
                    <div class="w-20"><label class="label" for="sp-icon">"Icon"</label><input id="sp-icon" class="input text-center" prop:value=icon maxlength="8" on:input=move |e| icon.set(event_target_value(&e)) /></div>
                    <div class="flex-1"><label class="label" for="sp-name">"Name"</label><input id="sp-name" class="input" required maxlength="80" prop:value=name on:input=move |e| name.set(event_target_value(&e)) placeholder="e.g. Payments Orchestration" autofocus /></div>
                </div>
                <div><label class="label" for="sp-desc">"Description (optional)"</label><input id="sp-desc" class="input" maxlength="300" prop:value=description on:input=move |e| description.set(event_target_value(&e)) /></div>
                <div>
                    <label class="label" for="sp-board">"Linked board"</label>
                    <select id="sp-board" class="input" prop:value=board on:change=move |e| board.set(event_target_value(&e))>
                        <option value="">"None — company-wide"</option>
                        {boards.into_iter().map(|x| view! { <option value=s(&x, "id")>{s(&x, "name")}</option> }).collect_view()}
                    </select>
                </div>
                <fieldset>
                    <legend class="label">"Who can see it"</legend>
                    <div class="flex flex-col gap-1">
                        {[("EDIT", "Everyone can edit", "Anyone in the workspace can read and edit"), ("VIEW", "Everyone can view", "Only people you add can edit"), ("RESTRICTED", "Restricted", "Only people you add can open it")]
                            .into_iter().map(|(v, l, d)| view! {
                                <label class="flex items-start gap-3 rounded-lg px-3 py-2 min-h-11 cursor-pointer hover:bg-surface-2 has-[:checked]:bg-brand-subtle">
                                    <input type="radio" name="sp-access" value=v prop:checked=move || access.get() == v on:change=move |_| access.set(v.to_string()) class="mt-1 accent-[#1268dc]" />
                                    <span><span class="block text-sm text-fg">{l}</span><span class="block text-xs text-muted">{d}</span></span>
                                </label>
                            }).collect_view()}
                    </div>
                </fieldset>
                <div class="flex justify-end gap-2">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary btn-sm" disabled=move || busy.get() || name.get().trim().is_empty()>{if is_edit { "Save" } else { "Create space" }}</button>
                </div>
            </form>
        </Modal>
    }
}

// ───────────── Page (reading view) ─────────────

fn text_class(t: &str) -> &'static str {
    match t {
        "h1" => "text-[32px] leading-[1.2] font-bold tracking-[-0.32px]",
        "h2" => "text-2xl leading-[1.25] font-bold tracking-[-0.12px]",
        "h3" => "text-xl leading-[1.3] font-semibold",
        "quote" => "text-base leading-[1.5] text-muted",
        "callout" => "text-sm leading-[1.5]",
        _ => "text-base leading-[1.5]",
    }
}

/// Inline text → elements (inline.tsx Inline). Never HTML.
fn inline_view(text: &str, embeds: &Value) -> AnyView {
    inline_tokens(text).into_iter().map(|t| match t {
        Tok::Text(x) => x.into_any(),
        Tok::Mention(n) => view! { <span class="rounded px-1 bg-brand-subtle text-brand-text text-[0.875em] leading-[1.5]">{format!("@{n}")}</span> }.into_any(),
        Tok::Task(n, id) => match embeds["tasks"][&id]["href"].as_str() {
            Some(h) => view! { <A href=h.to_string() attr:class="rounded px-1 bg-surface-2 text-fg text-[0.875em] font-medium hover:underline">{format!("#{n}")}</A> }.into_any(),
            None => view! { <span class="rounded px-1 bg-surface-2 text-fg text-[0.875em] font-medium">{format!("#{n}")}</span> }.into_any(),
        },
        Tok::Link(label, url) => match safe_href(&url) {
            Some(h) if h.starts_with('/') => view! { <A href=h attr:class="text-brand-text underline underline-offset-2">{label}</A> }.into_any(),
            Some(h) => view! { <a href=h target="_blank" rel="noopener noreferrer nofollow" class="text-brand-text underline underline-offset-2">{label}</a> }.into_any(),
            None => label.into_any(),
        },
        Tok::Bold(x) => view! { <strong class="font-semibold">{x}</strong> }.into_any(),
        Tok::Strike(x) => view! { <s>{x}</s> }.into_any(),
        Tok::Code(x) => view! { <code class="rounded bg-surface-2 px-1 font-mono text-[0.875em]">{x}</code> }.into_any(),
        Tok::Italic(x) => view! { <em>{x}</em> }.into_any(),
    }).collect_view().into_any()
}

fn read_text(b: &Value, embeds: &Value) -> AnyView {
    let text = s(b, "text");
    if text.is_empty() { return view! { <span class="text-faint">{if b["type"] == "p" { "\u{a0}" } else { "" }}</span> }.into_any(); }
    inline_view(&text, embeds)
}

fn status_tone(st: &str) -> &'static str {
    let l = st.to_lowercase();
    if l.contains("done") || l.contains("complete") { "tag-done" } else if l.contains("review") { "tag-warning" } else if l.contains("progress") || l.contains("doing") { "tag-progress" } else { "tag-new" }
}

fn embed_missing(msg: &'static str) -> AnyView { view! { <div class="rounded-lg border border-line px-4 py-3 text-xs text-muted">{msg}</div> }.into_any() }

fn block_view(bk: &Value, n: usize, embeds: &Value) -> AnyView {
    let t = s(bk, "type");
    let cls = text_class(&t);
    let text = |extra: &str| {
        let class = format!("{cls} {extra} min-h-[1.5em] whitespace-pre-wrap break-words");
        // Heading blocks sit under the page title (h1), so they read as levels 2-4.
        match t.as_str() {
            "h1" => view! { <h2 class=class>{read_text(bk, embeds)}</h2> }.into_any(),
            "h2" => view! { <h3 class=class>{read_text(bk, embeds)}</h3> }.into_any(),
            "h3" => view! { <h4 class=class>{read_text(bk, embeds)}</h4> }.into_any(),
            _ => view! { <div class=class>{read_text(bk, embeds)}</div> }.into_any(),
        }
    };
    match t.as_str() {
        "divider" => view! { <hr class="border-0 h-px bg-line my-2" /> }.into_any(),
        "bullet" | "numbered" | "todo" => {
            let checked = b(bk, "checked");
            let mark = match t.as_str() {
                "bullet" => view! { <span aria-hidden="true" class="shrink-0 w-3 text-base leading-[1.5] text-muted">"•"</span> }.into_any(),
                "numbered" => view! { <span aria-hidden="true" class="shrink-0 text-base leading-[1.5] text-muted tabular-nums">{format!("{n}.")}</span> }.into_any(),
                _ => view! {
                    <button type="button" role="checkbox" aria-checked=checked.to_string() aria-label=if checked { "Done" } else { "Not done" } disabled=true class="shrink-0 grid place-items-center size-11 -m-[13px] disabled:cursor-default">
                        <span class=if checked { "grid place-items-center size-[18px] rounded border-[1.5px] bg-brand border-focus" } else { "grid place-items-center size-[18px] rounded border-[1.5px] border-line-strong" }>
                            {checked.then(|| view! { <Svg html=lucide_w_check() /> })}
                        </span>
                    </button>
                }.into_any(),
            };
            view! {
                <div class="flex items-start gap-2.5">
                    <span class="pt-[3px]">{mark}</span>
                    <div class="flex-1 min-w-0">{text(if t == "todo" && checked { "line-through text-faint" } else { "text-fg" })}</div>
                </div>
            }.into_any()
        }
        "quote" => view! { <div class="border-l-2 border-line-strong pl-3.5">{text("")}</div> }.into_any(),
        "callout" => view! {
            <div class="flex gap-3 items-start rounded-lg bg-brand-subtle px-4 py-3.5">
                <span class="text-base leading-[1.5] shrink-0">{bk["emoji"].as_str().unwrap_or("💡").to_string()}</span>
                <div class="flex-1 min-w-0 text-fg">{text("")}</div>
            </div>
        }.into_any(),
        "toggle" => {
            let open = RwSignal::new(b(bk, "open"));
            let label = { let l = s(bk, "text"); if l.is_empty() { "toggle".to_string() } else { l } };
            let body = s(bk, "body");
            view! {
                <div>
                    <div class="flex items-start gap-2 pl-0">
                        <span class="pt-1.5">
                            <button type="button" on:click=move |_| open.update(|o| *o = !*o) aria-expanded=move || open.get().to_string()
                                aria-label=move || format!("{} {label}", if open.get() { "Collapse" } else { "Expand" }) class="shrink-0 grid place-items-center size-11 -m-4 mt-[-10px]">
                                {move || view! { <Svg html=lucide(if open.get() { lucide::CHEVRON_DOWN } else { lucide::CHEVRON_RIGHT }, "size-3 text-fg") /> }}
                            </button>
                        </span>
                        <div class="flex-1 min-w-0">{text("")}</div>
                    </div>
                    {move || open.get().then(|| view! { <div class="pl-5 pt-1.5 text-base leading-[1.5] text-muted"><span class="whitespace-pre-wrap">{body.clone()}</span></div> })}
                </div>
            }.into_any()
        }
        "code" => {
            let code = s(bk, "text");
            let c = ctx();
            let copy = code.clone();
            view! {
                <div class="flex flex-col gap-1.5 rounded-lg bg-surface-2 px-4 pt-3 pb-3.5">
                    <div class="flex items-center gap-2 text-xs leading-[1.5]">
                        <span class="flex-1 text-faint">{s(bk, "lang")}</span>
                        <button type="button" class="text-brand-text hover:underline" on:click=move |_| { copy_text(&copy); c.t.success("Code copied"); }>"Copy"</button>
                    </div>
                    <pre class="font-mono text-[13px] leading-[1.5] text-fg whitespace-pre overflow-x-auto min-h-[1.5em]">{code}</pre>
                </div>
            }.into_any()
        }
        "table" => {
            let rows: Vec<Vec<String>> = bk["rows"].as_array().map(|r| r.iter().map(|row| row.as_array().map(|c| c.iter().map(|x| x.as_str().unwrap_or_default().to_string()).collect()).unwrap_or_default()).collect()).unwrap_or_else(|| vec![vec![String::new()]]);
            let nrows = rows.len();
            view! {
                <div class="rounded-lg border border-line overflow-hidden">
                    <table class="w-full table-fixed border-collapse text-xs leading-[1.5]">
                        <tbody>
                            {rows.into_iter().enumerate().map(|(r, row)| { let ncols = row.len(); view! {
                                <tr class=if r == 0 { "bg-surface-2" } else { "" }>
                                    {row.into_iter().enumerate().map(|(ci, cell)| view! {
                                        <td class=format!("border-line px-3 py-[9px] align-top {} {} {}", if ci + 1 < ncols { "border-r" } else { "" }, if r + 1 < nrows { "border-b" } else { "" }, if r == 0 { "font-medium leading-[1.3] text-muted" } else { "text-fg" })>
                                            {inline_view(&cell, embeds)}
                                        </td>
                                    }).collect_view()}
                                </tr>
                            }}).collect_view()}
                        </tbody>
                    </table>
                </div>
            }.into_any()
        }
        "task" => {
            let id = s(bk, "ref");
            let e = &embeds["tasks"][&id];
            if !e.is_object() { return embed_missing("Task not found, or you don’t have access to it."); }
            let running = b(e, "running");
            let status = s(e, "status");
            let (href, et) = (s(e, "href"), s(e, "title"));
            let assignee = e["assignee"].as_str().map(str::to_string);
            let logged = ui::fmt_duration(e["loggedSec"].as_i64().unwrap_or(0), false);
            view! {
                <A href=href attr:class="flex items-center gap-3 rounded-lg border border-line bg-surface px-4 py-3 hover:border-line-strong">
                    <Svg html=lucide(lc::SQUARE_CHECK, "size-4 text-brand-text shrink-0") />
                    <span class="flex-1 min-w-0 text-sm leading-[1.5] font-semibold text-fg truncate">{et}</span>
                    <span class=status_tone(&status)>{status.clone()}</span>
                    {match assignee { Some(a) => view! { <Avatar name=a size=24 /> }.into_any(), None => view! { <span class="text-xs text-faint">"Unassigned"</span> }.into_any() }}
                    <span class=if running { "text-xs tabular-nums whitespace-nowrap text-brand-text" } else { "text-xs tabular-nums whitespace-nowrap text-muted" }>
                        {running.then(|| view! { <span class="inline-block size-2 rounded-full bg-brand mr-1.5 align-middle" aria-label="Timer running"></span> })}
                        {logged}
                    </span>
                </A>
            }.into_any()
        }
        "contract" => {
            let id = s(bk, "ref");
            let e = &embeds["contracts"][&id];
            if !e.is_object() { return embed_missing("Contract not found, or you don’t have access to it."); }
            let st = s(e, "status");
            let tone = match st.as_str() { "COMPLETED" => "tag-done", "SENT" => "tag-warning", "DECLINED" | "VOID" => "tag-delayed", _ => "tag-new" };
            let label = { let mut ch = st.chars(); ch.next().map(|f| format!("{f}{}", ch.as_str().to_lowercase())).unwrap_or_default() };
            let (href, et) = (s(e, "href"), s(e, "title"));
            let signed = format!("{}/{} signed", e["signed"].as_i64().unwrap_or(0), e["signers"].as_i64().unwrap_or(0));
            view! {
                <A href=href attr:class="flex items-center gap-3 rounded-lg border border-line bg-surface px-4 py-3 hover:border-line-strong">
                    <Svg html=lucide(lc::SIGNATURE, "size-4 text-brand-text shrink-0") />
                    <span class="flex-1 min-w-0 text-sm leading-[1.5] font-semibold text-fg truncate">{et}</span>
                    <span class=tone>{label}</span>
                    <span class="text-xs text-muted whitespace-nowrap">{signed}</span>
                </A>
            }.into_any()
        }
        "timesheet" => {
            let id = s(bk, "ref");
            let e = &embeds["boards"][&id];
            if !e.is_object() { return embed_missing("Board not found."); }
            let people = e["people"].as_i64().unwrap_or(0);
            let (href, bname) = (s(e, "href"), s(e, "name"));
            let hours = format!("{:.1} h", e["sec"].as_f64().unwrap_or(0.0) / 3600.0);
            view! {
                <A href=href attr:class="flex items-center gap-3 rounded-lg border border-line bg-surface px-4 py-3 hover:border-line-strong">
                    <Svg html=lucide(lucide::TIMER, "size-4 text-brand-text shrink-0") />
                    <span class="flex-1 min-w-0">
                        <span class="block text-sm leading-[1.5] font-semibold text-fg truncate">{format!("Hours on {bname}")}</span>
                        <span class="block text-xs leading-[1.5] text-faint">{format!("Last 14 days · {people} {}", if people == 1 { "person" } else { "people" })}</span>
                    </span>
                    <span class="text-xl leading-[1.3] font-semibold tabular-nums">{hours}</span>
                </A>
            }.into_any()
        }
        _ => view! { <div class="text-fg">{text("")}</div> }.into_any(),
    }
}
fn lucide_w_check() -> String { ui::lucide_w(lucide::CHECK, "size-3 text-ink", 3.0) }

fn cover_css(key: &str) -> Option<&'static str> {
    match key {
        "blue" => Some("linear-gradient(90deg, rgba(23,117,245,0.55), rgba(125,59,237,0.35))"),
        "teal" => Some("linear-gradient(90deg, rgba(25,237,242,0.35), rgba(23,117,245,0.35))"),
        "amber" => Some("linear-gradient(90deg, rgba(245,184,61,0.4), rgba(255,158,155,0.3))"),
        _ => None,
    }
}

fn prop(icon: &'static str, label: &'static str, body: AnyView) -> impl IntoView {
    view! {
        <div class="group/prop flex items-center gap-2.5 min-h-6">
            <dt class="flex items-center gap-2 w-[150px] h-6 shrink-0"><Svg html=lucide(icon, "size-3.5 text-subtle") /><span class="text-xs leading-[1.5] text-faint">{label}</span></dt>
            <dd class="min-w-0">{body}</dd>
        </div>
    }
}

#[component]
pub fn PageView() -> impl IntoView {
    document().set_title("Notes");
    let c = ctx();
    let params = use_params_map();
    let (data, err) = loader(c, move || params.with(|p| p.get("id")).map(|id| format!("/api/notes/pages/{id}")));
    move || match (data.get(), err.get()) {
        (_, Some(e)) if e.contains("access") => no_access("You don’t have access to this page", "It may have been deleted, or it’s shared with specific people only. Ask the page owner to share it with you.", "/notes", "Back to Notes home").into_any(),
        (_, Some(e)) => load_error(e).into_any(),
        (None, _) => loading().into_any(),
        (Some(p), _) if b(&p, "trashed") => no_access("This page is in Trash", "Pages stay in Trash for 30 days. Restore it from Trash to keep editing.", "/notes/trash", "Open Trash").into_any(),
        (Some(p), _) => page_body(p).into_any(),
    }
}

const MENU_ITEM: &str = "w-full flex items-center gap-2.5 rounded px-2.5 py-[7px] min-h-9 text-left text-xs leading-[1.5] text-fg hover:bg-hover";

fn page_body(p: Value) -> impl IntoView {
    let c = ctx();
    let id = s(&p, "id");
    let title = s(&p, "title");
    let shown_title = if title.is_empty() { "Untitled".to_string() } else { title.clone() };
    let level = s(&p, "level");
    let can_edit = level == "EDIT" || level == "FULL";
    let full = level == "FULL";
    let favorite = b(&p, "favorite");
    let more = RwSignal::new(false);
    let moving = RwSignal::new(false);
    let embeds = p["embeds"].clone();
    let blocks = arr(&p, "blocks");
    let cover = p["cover"].as_str().and_then(cover_css);
    let last = p["lastEdit"].clone();
    let status = p["status"].as_str().map(str::to_string);
    let tags = arr(&p, "tags");
    let linked = arr(&p, "linkedTasks");
    let all_tasks = RwSignal::new(false);
    let versions = p["versions"].as_i64().unwrap_or(0).max(1);
    let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" { more.set(false) });
    on_cleanup(move || esc.remove());

    let act = Callback::new(move |what: &'static str| {
        more.set(false);
        let id = id.clone();
        let title = shown_title.clone();
        match what {
            "favorite" => spawn_local(async move { if call(c.t, format!("/api/notes/pages/{id}/favorite"), json!({})).await.is_some() { c.refresh(); } }),
            "link" => { copy_text(&format!("{}/notes/p/{id}", window().location().origin().unwrap_or_default())); c.t.success("Link copied"); }
            "duplicate" => spawn_local(async move {
                if let Some(r) = call(c.t, format!("/api/notes/pages/{id}/duplicate"), json!({})).await { c.t.success("Page duplicated"); c.refresh(); c.go(&format!("/notes/p/{}", s(&r, "id"))); }
            }),
            "move" => moving.set(true),
            "trash" => spawn_local(async move {
                if call(c.t, format!("/api/notes/pages/{id}/trash"), json!({})).await.is_some() {
                    let rid = id.clone();
                    c.t.action(format!("“{title}” moved to Trash"), "Undo", true, move || {
                        let rid = rid.clone();
                        spawn_local(async move { if call(c.t, format!("/api/notes/pages/{rid}/restore"), json!({})).await.is_some() { c.refresh(); c.go(&format!("/notes/p/{rid}")); } });
                    });
                    c.refresh();
                    c.go("/notes");
                }
            }),
            _ => {}
        }
    });
    let item = move |what: &'static str, label: &'static str, icon: &'static str, danger: bool| view! {
        <button type="button" role="menuitem" class=if danger { format!("{MENU_ITEM} !text-delayed") } else { MENU_ITEM.to_string() } on:click=move |_| act.run(what)>
            <Svg html=lucide(icon, if danger { "size-4" } else { "size-4 text-subtle" }) />{label}
        </button>
    };
    let empty = blocks.iter().all(|bk| bk["type"] == "p" && s(bk, "text").trim().is_empty());
    let mut n = 0usize;
    let rendered: Vec<AnyView> = blocks.iter().filter(|_| !empty).map(|bk| {
        n = if bk["type"] == "numbered" { n + 1 } else { 0 };
        block_view(bk, n.max(1), &embeds)
    }).collect();
    let page_id = s(&p, "id");
    view! {
        <div class="min-h-full flex flex-col">
            <div class="sticky top-0 z-30 bg-ink flex items-center gap-2.5 px-5 py-2.5 min-h-16">
                <nav aria-label="Breadcrumb" class="flex items-center gap-2.5 shrink-0 max-w-[50%] overflow-hidden text-xs leading-[1.5] whitespace-nowrap">
                    {arr(&p, "crumbs").into_iter().map(|cr| view! {
                        <span class="flex items-center gap-2.5 min-w-0">
                            <A href=s(&cr, "href") attr:class="text-muted hover:text-fg truncate max-w-[200px]">{s(&cr, "label")}</A>
                            <span class="text-faint" aria-hidden="true">"/"</span>
                        </span>
                    }).collect_view()}
                    <span class="text-fg truncate max-w-[260px]" aria-current="page">{if title.is_empty() { "Untitled".to_string() } else { title.clone() }}</span>
                </nav>
                <span class="hidden lg:flex items-center gap-1.5 rounded-full border border-hover bg-surface-2 pl-2 pr-2.5 py-[3px] text-xs leading-[1.5] text-muted min-w-0 shrink max-w-[420px]">
                    <Svg html=lucide(lucide::USERS, "size-3 text-subtle shrink-0") /><span class="truncate">{s(&p, "badge")}</span>
                </span>
                {if can_edit {
                    view! { <span class="tag-new" title="Pages open read-only in the Rust build for now. Editing, comments, sharing and history come next.">"Read-only here"</span> }.into_any()
                } else {
                    view! { <span class="tag-new">{if level == "COMMENT" { "Can comment" } else { "View only" }}</span> }.into_any()
                }}
                <span class="flex-1"></span>
                <span class="shrink-0 text-xs leading-[1.5] whitespace-nowrap text-faint" role="status">{format!("Edited {}", when(&s(&last, "at")))}</span>
                <div class="relative shrink-0">
                    <button type="button" aria-label="More" aria-haspopup="menu" aria-expanded=move || more.get().to_string() on:click=move |_| more.update(|m| *m = !*m)
                        class="relative grid place-items-center size-[35px] rounded-full bg-surface-2 border border-hover hover:bg-hover before:absolute before:-inset-[5px] before:content-['']">
                        <Svg html=lucide(lucide::ELLIPSIS, "size-[18px] text-subtle") />
                    </button>
                    {move || more.get().then(|| view! {
                        <div class="fixed inset-0 z-30" on:click=move |_| more.set(false)></div>
                        <div role="menu" class="absolute right-0 top-full mt-1 z-40 w-[240px] rounded-xl border border-line-strong bg-surface-2 p-1.5 shadow-elev-2">
                            {item("favorite", if favorite { "Remove from favorites" } else { "Add to favorites" }, lc::STAR, false)}
                            {item("link", "Copy link", lc::LINK_2, false)}
                            {item("duplicate", "Duplicate", lucide::COPY, false)}
                            {full.then(|| item("move", "Move to…", lc::FOLDER_INPUT, false))}
                            {can_edit.then(|| view! { <div class="h-px bg-line my-1"></div>{item("trash", "Move to Trash", lucide::TRASH_2, true)} })}
                        </div>
                    })}
                </div>
            </div>
            {cover.map(|bg| view! { <div class="h-40 shrink-0 w-full" style=format!("background:{bg}") aria-hidden="true"></div> })}
            <div class=if cover.is_some() { "relative flex items-start justify-center px-4 md:px-16 xl:px-24 pb-16 pt-[37px]" } else { "relative flex items-start justify-center px-4 md:px-16 xl:px-24 pb-16 pt-12" }>
                <article class="flex flex-col gap-3.5 w-full max-w-[720px]" aria-label=if title.is_empty() { "Untitled".to_string() } else { title.clone() }>
                    <span class="self-start text-[48px] leading-[1.1] font-semibold tracking-[-0.72px]">{page_icon(&s(&p, "icon"), "", 48)}</span>
                    <h1 class="text-[48px] leading-[1.1] font-semibold tracking-[-0.72px] text-fg">{if title.is_empty() { "Untitled".to_string() } else { title.clone() }}</h1>
                    <dl class="flex flex-col gap-1.5">
                        {prop(lucide::USERS, "Owner", match p["owner"].as_object() {
                            Some(o) => { let nm = o["name"].as_str().unwrap_or_default().to_string(); view! { <span class="flex items-center gap-1.5 min-h-6"><Avatar name=nm.clone() size=24 /><span class="text-xs leading-[1.5] text-fg">{nm}</span></span> }.into_any() }
                            None => view! { <span class="text-faint">"—"</span> }.into_any(),
                        })}
                        {prop(lc::SQUARE_CHECK, "Status", match status.as_deref() {
                            Some(st) => { let (l, tone) = match st { "IN_REVIEW" => ("In review", "tag-warning"), "APPROVED" => ("Approved", "tag-done"), _ => ("Draft", "tag-new") };
                                view! { <span class=format!("{tone} font-medium leading-[1.3] py-0.5")>{l}</span> }.into_any() }
                            None => view! { <span class="text-xs text-faint">"—"</span> }.into_any(),
                        })}
                        {prop(lucide::KANBAN, "Project", match p["board"].as_object() {
                            Some(bd) => { let (bid, bname) = (bd["id"].as_str().unwrap_or_default().to_string(), bd["name"].as_str().unwrap_or_default().to_string()); view! {
                                <A href=format!("/boards/{bid}") attr:class="flex items-center gap-1.5 rounded bg-surface-2 px-2 py-[3px] text-xs leading-[1.3] font-medium text-fg hover:bg-hover">
                                    <Svg html=lucide(lucide::KANBAN, "size-3 text-brand-text") />{bname}
                                </A>
                            }.into_any() },
                            None => view! { <span class="text-xs text-faint">"—"</span> }.into_any(),
                        })}
                        {prop(lc::LINK_2, "Linked tasks", {
                            let total = linked.len();
                            view! {
                                <div class="relative flex flex-wrap items-center gap-1.5">
                                    {move || linked.iter().take(if all_tasks.get() { 50 } else { 1 }).map(|t| { let (href, tt) = (s(t, "href"), s(t, "title")); view! {
                                        <span class="flex items-center rounded bg-surface-2">
                                            <A href=href attr:class="flex items-center gap-1.5 px-2 py-[3px] text-xs leading-[1.3] font-medium text-fg hover:underline"><Svg html=lucide(lc::SQUARE_CHECK, "size-3 text-brand-text") />{tt}</A>
                                        </span>
                                    }}).collect_view()}
                                    {move || (total > 1 && !all_tasks.get()).then(|| view! { <button type="button" on:click=move |_| all_tasks.set(true) class="text-xs leading-[1.5] text-faint hover:text-fg">{format!("+{}", total - 1)}</button> })}
                                    {(total == 0).then(|| view! { <span class="text-xs text-faint">"—"</span> })}
                                </div>
                            }.into_any()
                        })}
                        {prop(lucide::HASH, "Tags", if tags.is_empty() { view! { <span class="text-xs text-faint">"—"</span> }.into_any() } else {
                            view! { <span class="flex flex-wrap items-center gap-1.5 min-h-6">{tags.into_iter().enumerate().map(|(i, t)| view! {
                                <span class=if i == 0 { "tag-progress font-medium leading-[1.3] py-0.5" } else { "tag-new font-medium leading-[1.3] py-0.5" }>{t.as_str().unwrap_or_default().to_string()}</span>
                            }).collect_view()}</span> }.into_any()
                        })}
                        {prop(lucide::CLOCK, "Last edited", view! { <span class="text-xs leading-[1.5] text-muted">{format!("{} · {} · version {versions}", s(&last, "name"), when(&s(&last, "at")))}</span> }.into_any())}
                    </dl>
                    <div class="h-px bg-line"></div>
                    {empty.then(|| view! { <p class="text-base text-faint">"This page is empty."</p> })}
                    {rendered}
                </article>
            </div>
            {move || moving.get().then(|| view! { <MoveModal page_id=page_id.clone() close=Callback::new(move |_| moving.set(false)) /> })}
        </div>
    }
}

/// More → Move to… (MoveModal.tsx).
#[component]
fn MoveModal(page_id: String, close: Callback<()>) -> impl IntoView {
    let c = ctx();
    let targets = RwSignal::new(None::<Vec<Value>>);
    let space = RwSignal::new(String::new());
    let parent = RwSignal::new(String::new());
    let pid = page_id.clone();
    spawn_local(async move {
        let list = api::get::<Value>(&format!("/api/notes/pages/{pid}/move-targets")).await.map(|v| arr(&v, "spaces")).unwrap_or_default();
        let first = list.iter().find(|x| b(x, "current")).or(list.first()).map(|x| s(x, "id")).unwrap_or_default();
        space.try_set(first);
        targets.try_set(Some(list));
    });
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let body = json!({ "spaceId": space.get_untracked(), "parentId": parent.get_untracked() });
        let id = page_id.clone();
        spawn_local(async move {
            if call(c.t, format!("/api/notes/pages/{id}/move"), body).await.is_some() { c.t.success("Page moved"); close.run(()); c.refresh(); }
        });
    };
    view! {
        <Modal title="Move page".to_string() description="Subpages move with it. Sharing follows the new space unless the page is restricted." close=close>
            {move || match targets.get() {
                None => view! { <div class="space-y-3" aria-busy="true" aria-label="Loading"><div class="h-11 rounded bg-surface-2 animate-pulse"></div><div class="h-11 rounded bg-surface-2 animate-pulse"></div></div> }.into_any(),
                Some(list) => {
                    let l2 = list.clone();
                    view! {
                        <form class="flex flex-col gap-4" on:submit=submit.clone()>
                            <div><label class="label" for="mv-space">"Space"</label>
                                <select id="mv-space" class="input" prop:value=space on:change=move |e| { space.set(event_target_value(&e)); parent.set(String::new()); }>
                                    {list.into_iter().map(|x| view! { <option value=s(&x, "id")>{s(&x, "name")}</option> }).collect_view()}
                                </select></div>
                            <div><label class="label" for="mv-parent">"Inside page"</label>
                                <select id="mv-parent" class="input" prop:value=parent on:change=move |e| parent.set(event_target_value(&e))>
                                    <option value="">"Top level of the space"</option>
                                    {move || l2.iter().find(|x| s(x, "id") == space.get()).map(|x| arr(x, "pages")).unwrap_or_default().into_iter().map(|pg| view! {
                                        <option value=s(&pg, "id")>{format!("{}{}", "\u{a0}\u{a0}".repeat(pg["depth"].as_u64().unwrap_or(0) as usize), s(&pg, "title"))}</option>
                                    }).collect_view()}
                                </select></div>
                            <div class="flex justify-end gap-2">
                                <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                                <button type="submit" class="btn-primary btn-sm" disabled=move || space.get().is_empty()>"Move"</button>
                            </div>
                        </form>
                    }.into_any()
                }
            }}
        </Modal>
    }
}
