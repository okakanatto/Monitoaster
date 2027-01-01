//! ウィンドウに結び付けるデータの表。スレッドごとに持ち、ハンドルで引く。
//!
//! ウィンドウの中(`GWLP_USERDATA` やウィンドウプロパティ)には置かない。そこは同じ権限のほかのプロセスが書き換え
//! られるので、ポインターを置いても信用できない。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::thread::LocalKey;

use windows::Win32::Foundation::HWND;

/// ウィンドウごとに1つのデータ。`thread_local!` に置いて使う。
///
/// データは [`Rc`] で受け渡す。使っている間にウィンドウが破棄されても、使い終わるまで残る。
///
/// スレッドが終わるときは、表が先に片付き、残っていたウィンドウへのメッセージがあとから届くことがある。そのときは、
/// 何も結び付いていないものとして扱う。
pub(in crate::platform) struct WindowData<T: 'static>(RefCell<HashMap<usize, Rc<T>>>);

impl<T> Default for WindowData<T> {
    fn default() -> Self {
        Self(RefCell::default())
    }
}

impl<T> WindowData<T> {
    pub(in crate::platform) fn get(table: &'static LocalKey<Self>, hwnd: HWND) -> Option<Rc<T>> {
        let get = |data: &Self| data.0.borrow().get(&hwnd.0.addr()).cloned();
        table.try_with(get).ok().flatten()
    }

    /// 前に結び付けたものがあれば、置き換える。
    pub(in crate::platform) fn insert(table: &'static LocalKey<Self>, hwnd: HWND, data: Rc<T>) {
        let insert = |table: &Self| table.0.borrow_mut().insert(hwnd.0.addr(), data);
        let old = table.try_with(insert);
        drop(old);
    }

    /// 手放す。最後の1つなら、ここで片付く。片付ける途中でまた表を使えるよう、表を借り終えてから捨てる。
    pub(in crate::platform) fn remove(table: &'static LocalKey<Self>, hwnd: HWND) {
        let old = table.try_with(|data| data.0.borrow_mut().remove(&hwnd.0.addr()));
        drop(old);
    }

    /// 結び付いているウィンドウの数。
    #[cfg(test)]
    pub(in crate::platform) fn count(table: &'static LocalKey<Self>) -> usize {
        table.with(|data| data.0.borrow().len())
    }
}
