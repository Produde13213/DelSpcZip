//! Batch operation queue for multiple extract/create operations.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::collections::VecDeque;
use crate::settings::{CompressionMethodSetting, Settings};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchOperationType {
    Extract,
    Create,
}

#[derive(Debug, Clone)]
pub struct BatchOperation {
    pub id: usize,
    pub op_type: BatchOperationType,
    pub input: PathBuf,
    pub output: PathBuf,
    pub password: Option<String>,
    pub force: bool,
    pub reclaim: bool, // for extract
    pub jobs: usize,
    pub compression: CompressionMethodSetting, // for create
    pub aes: bool, // for create
    pub status: BatchStatus,
    pub progress: f32, // 0.0 to 1.0
    pub error: Option<String>,
    pub bytes_processed: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Cancelled,
    Skipped,
}

impl Default for BatchStatus {
    fn default() -> Self {
        BatchStatus::Pending
    }
}

#[derive(Debug, Clone, Default)]
pub struct BatchQueue {
    operations: VecDeque<BatchOperation>,
    next_id: usize,
    max_concurrent: usize,
    running_count: usize,
}

impl BatchQueue {
    pub fn new(max_concurrent: usize) -> Self {
        Self {
            operations: VecDeque::new(),
            next_id: 0,
            max_concurrent: max_concurrent.max(1),
            running_count: 0,
        }
    }
    
    pub fn add_extract(&mut self, input: PathBuf, output: PathBuf, settings: &Settings) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        
        let op = BatchOperation {
            id,
            op_type: BatchOperationType::Extract,
            input,
            output,
            password: None,
            force: settings.default_force,
            reclaim: settings.default_reclaim,
            jobs: if settings.default_jobs == 0 { 
                std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8) 
            } else { 
                settings.default_jobs 
            },
            compression: CompressionMethodSetting::Deflate,
            aes: true,
            status: BatchStatus::Pending,
            progress: 0.0,
            error: None,
            bytes_processed: 0,
            total_bytes: 0,
        };
        
        self.operations.push_back(op);
        id
    }
    
    pub fn add_create(&mut self, input: PathBuf, output: PathBuf, settings: &Settings) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        
        let op = BatchOperation {
            id,
            op_type: BatchOperationType::Create,
            input,
            output,
            password: None,
            force: settings.default_force,
            reclaim: false,
            jobs: if settings.default_jobs == 0 { 
                std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8) 
            } else { 
                settings.default_jobs 
            },
            compression: settings.default_compression,
            aes: settings.default_aes,
            status: BatchStatus::Pending,
            progress: 0.0,
            error: None,
            bytes_processed: 0,
            total_bytes: 0,
        };
        
        self.operations.push_back(op);
        id
    }
    
    pub fn get_pending(&mut self) -> Option<BatchOperation> {
        if self.running_count >= self.max_concurrent {
            return None;
        }
        
        // Find first pending operation
        if let Some(pos) = self.operations.iter().position(|op| op.status == BatchStatus::Pending) {
            if let Some(mut op) = self.operations.remove(pos) {
                op.status = BatchStatus::Running;
                self.running_count += 1;
                self.operations.push_front(op.clone());
                return Some(op);
            }
        }
        None
    }
    
    pub fn mark_completed(&mut self, id: usize) {
        if let Some(op) = self.operations.iter_mut().find(|op| op.id == id) {
            op.status = BatchStatus::Completed;
            op.progress = 1.0;
            self.running_count = self.running_count.saturating_sub(1);
        }
    }
    
    pub fn mark_failed(&mut self, id: usize, error: String) {
        if let Some(op) = self.operations.iter_mut().find(|op| op.id == id) {
            op.status = BatchStatus::Failed;
            op.error = Some(error);
            self.running_count = self.running_count.saturating_sub(1);
        }
    }
    
    pub fn update_progress(&mut self, id: usize, progress: f32, bytes_processed: u64, total_bytes: u64) {
        if let Some(op) = self.operations.iter_mut().find(|op| op.id == id) {
            op.progress = progress.clamp(0.0, 1.0);
            op.bytes_processed = bytes_processed;
            op.total_bytes = total_bytes;
        }
    }
    
    pub fn cancel(&mut self, id: usize) {
        if let Some(op) = self.operations.iter_mut().find(|op| op.id == id) {
            if op.status == BatchStatus::Pending {
                op.status = BatchStatus::Cancelled;
            } else if op.status == BatchStatus::Running {
                // Signal cancellation - the worker should check this
                op.status = BatchStatus::Cancelled;
                self.running_count = self.running_count.saturating_sub(1);
            }
        }
    }
    
    pub fn cancel_all(&mut self) {
        for op in &mut self.operations {
            if op.status == BatchStatus::Pending || op.status == BatchStatus::Running {
                op.status = BatchStatus::Cancelled;
            }
        }
        self.running_count = 0;
    }
    
    pub fn remove(&mut self, id: usize) -> bool {
        if let Some(pos) = self.operations.iter().position(|op| op.id == id) {
            let op = &self.operations[pos];
            if op.status == BatchStatus::Running {
                self.running_count = self.running_count.saturating_sub(1);
            }
            self.operations.remove(pos);
            true
        } else {
            false
        }
    }
    
    pub fn clear_completed(&mut self) {
        self.operations.retain(|op| op.status != BatchStatus::Completed && op.status != BatchStatus::Failed && op.status != BatchStatus::Cancelled);
    }
    
    pub fn get_all(&self) -> Vec<BatchOperation> {
        self.operations.iter().cloned().collect()
    }
    
    pub fn get_by_id(&self, id: usize) -> Option<BatchOperation> {
        self.operations.iter().find(|op| op.id == id).cloned()
    }
    
    pub fn stats(&self) -> BatchStats {
        let mut stats = BatchStats::default();
        for op in &self.operations {
            match op.status {
                BatchStatus::Pending => stats.pending += 1,
                BatchStatus::Running => stats.running += 1,
                BatchStatus::Completed => stats.completed += 1,
                BatchStatus::Failed => stats.failed += 1,
                BatchStatus::Cancelled => stats.cancelled += 1,
                BatchStatus::Skipped => stats.skipped += 1,
            }
            stats.total_bytes += op.total_bytes;
            stats.bytes_processed += op.bytes_processed;
        }
        stats.total = self.operations.len();
        stats
    }
    
    pub fn is_empty(&self) -> bool {
        self.operations.is_empty()
    }
    
    pub fn len(&self) -> usize {
        self.operations.len()
    }
}

#[derive(Debug, Clone, Default)]
pub struct BatchStats {
    pub total: usize,
    pub pending: usize,
    pub running: usize,
    pub completed: usize,
    pub failed: usize,
    pub cancelled: usize,
    pub skipped: usize,
    pub total_bytes: u64,
    pub bytes_processed: u64,
}

impl BatchStats {
    pub fn overall_progress(&self) -> f32 {
        if self.total_bytes == 0 {
            if self.total == 0 { return 1.0; }
            return self.completed as f32 / self.total as f32;
        }
        self.bytes_processed as f32 / self.total_bytes as f32
    }
    
    pub fn is_done(&self) -> bool {
        self.running == 0 && self.pending == 0
    }
}

/// Thread-safe batch queue for use across threads
pub type SharedBatchQueue = Arc<Mutex<BatchQueue>>;

pub fn create_shared_queue(max_concurrent: usize) -> SharedBatchQueue {
    Arc::new(Mutex::new(BatchQueue::new(max_concurrent)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use std::path::PathBuf;
    
    #[test]
    fn test_batch_queue_basic() {
        let settings = Settings::default();
        let mut queue = BatchQueue::new(2);
        
        let id1 = queue.add_extract(PathBuf::from("a.zip"), PathBuf::from("out1"), &settings);
        let id2 = queue.add_extract(PathBuf::from("b.zip"), PathBuf::from("out2"), &settings);
        
        assert_eq!(queue.len(), 2);
        
        let op1 = queue.get_pending().unwrap();
        assert_eq!(op1.id, id1);
        assert_eq!(op1.status, BatchStatus::Running);
        
        let op2 = queue.get_pending().unwrap();
        assert_eq!(op2.id, id2);
        
        // Third should return None (max_concurrent = 2)
        assert!(queue.get_pending().is_none());
        
        // Complete id1 - id2 is still running, so no new pending items
        queue.mark_completed(id1);
        assert!(queue.get_pending().is_none());
        
        // Complete id2 - now queue should be done
        queue.mark_completed(id2);
        let stats = queue.stats();
        assert_eq!(stats.completed, 2);
        assert!(stats.is_done());
    }
}