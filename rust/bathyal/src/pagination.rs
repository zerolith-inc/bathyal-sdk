use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures_core::Stream;

use crate::error::BathyalError;

const MAX_PAGE_LIMIT: i64 = 100;

type PageFuture<T> =
    Pin<Box<dyn Future<Output = Result<(Vec<T>, Option<String>), BathyalError>> + Send>>;
type FetchPageFn<T> = Box<dyn FnMut(i64, Option<String>) -> PageFuture<T> + Send>;

/// Async stream and page-fetching iterator capped at a caller-supplied `max_items`.
pub struct Paginator<T> {
    max_items: usize,
    requested_limit: Option<i64>,
    yielded: usize,
    cursor: Option<String>,
    buffer: VecDeque<T>,
    no_more_pages: bool,
    finished: bool,
    in_flight: Option<PageFuture<T>>,
    fetch_page: FetchPageFn<T>,
}

impl<T> Unpin for Paginator<T> {}

pub(crate) fn paginate<T, F, Fut>(
    max_items: usize,
    requested_limit: Option<i64>,
    initial_cursor: Option<String>,
    mut fetch_page: F,
) -> Paginator<T>
where
    T: Send + 'static,
    F: FnMut(i64, Option<String>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<(Vec<T>, Option<String>), BathyalError>> + Send + 'static,
{
    Paginator {
        max_items,
        requested_limit,
        yielded: 0,
        cursor: initial_cursor,
        buffer: VecDeque::new(),
        no_more_pages: false,
        finished: max_items == 0,
        in_flight: None,
        fetch_page: Box::new(move |limit, cursor| Box::pin(fetch_page(limit, cursor))),
    }
}

impl<T> Paginator<T> {
    /// Fetches and yields the next item from the paginated stream.
    pub async fn next(&mut self) -> Option<Result<T, BathyalError>> {
        std::future::poll_fn(|cx| Pin::new(&mut *self).poll_next(cx)).await
    }

    /// Collects all remaining items up to `max_items`.
    pub async fn collect_all(mut self) -> Result<Vec<T>, BathyalError> {
        let mut items = Vec::with_capacity(self.max_items.min(100));
        while let Some(item) = self.next().await {
            items.push(item?);
        }
        Ok(items)
    }
}

impl<T> Stream for Paginator<T> {
    type Item = Result<T, BathyalError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            if self.finished || self.yielded >= self.max_items {
                self.finished = true;
                self.buffer.clear();
                return Poll::Ready(None);
            }

            if let Some(item) = self.buffer.pop_front() {
                self.yielded += 1;
                if self.yielded >= self.max_items {
                    self.finished = true;
                    self.buffer.clear();
                }
                return Poll::Ready(Some(Ok(item)));
            }

            if self.no_more_pages {
                self.finished = true;
                return Poll::Ready(None);
            }

            if self.in_flight.is_none() {
                let remaining = (self.max_items - self.yielded) as i64;
                let page_limit = self
                    .requested_limit
                    .unwrap_or(remaining)
                    .min(remaining)
                    .clamp(1, MAX_PAGE_LIMIT);
                let cursor = self.cursor.take();
                let fut = (self.fetch_page)(page_limit, cursor);
                self.in_flight = Some(fut);
            }

            let fut = self.in_flight.as_mut().expect("in_flight future set");
            match fut.as_mut().poll(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Ok((items, next_cursor))) => {
                    self.in_flight = None;
                    if items.is_empty() {
                        self.finished = true;
                        return Poll::Ready(None);
                    }
                    self.buffer.extend(items);
                    match next_cursor.filter(|c| !c.is_empty()) {
                        Some(next) => self.cursor = Some(next),
                        None => self.no_more_pages = true,
                    }
                }
                Poll::Ready(Err(err)) => {
                    self.in_flight = None;
                    self.finished = true;
                    return Poll::Ready(Some(Err(err)));
                }
            }
        }
    }
}
