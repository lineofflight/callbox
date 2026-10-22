//! The little of Core ML the recogniser needs: load a compiled model, make
//! and read multi-arrays, run a prediction, and ask where a model would run.
//! Every call into Core ML is here.

use anyhow::{Context, Result, anyhow, bail};
use block2::{RcBlock, StackBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, ClassType};
use objc2_core_ml::{
    MLComputePlan, MLComputeUnits, MLDictionaryFeatureProvider, MLFeatureProvider, MLFeatureValue,
    MLGPUComputeDevice, MLModel, MLModelConfiguration, MLModelStructureProgramBlock, MLMultiArray,
    MLMultiArrayDataType, MLNeuralEngineComputeDevice,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSError, NSNumber, NSObjectProtocol, NSString, NSURL,
};
use std::cell::Cell;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::NonNull;
use std::sync::mpsc;
use std::time::Duration;

pub type Output = Retained<ProtocolObject<dyn MLFeatureProvider>>;

fn describe(error: &NSError) -> anyhow::Error {
    anyhow!("{}", error.localizedDescription())
}

fn url(path: &Path) -> Result<Retained<NSURL>> {
    NSURL::from_directory_path(path).ok_or_else(|| anyhow!("{} is not a path", path.display()))
}

fn configuration(units: MLComputeUnits) -> Retained<MLModelConfiguration> {
    // SAFETY: a fresh configuration, set before anything else sees it.
    unsafe {
        let configuration = MLModelConfiguration::new();
        configuration.setComputeUnits(units);
        configuration
    }
}

/// Load the compiled model (`.mlmodelc`) at `path` to run on `units`.
pub fn load(path: &Path, units: MLComputeUnits) -> Result<Retained<MLModel>> {
    let url = url(path)?;
    let configuration = configuration(units);
    // SAFETY: both arguments are valid objects; the error is returned, not thrown.
    unsafe { MLModel::modelWithContentsOfURL_configuration_error(&url, &configuration) }
        .map_err(|e| describe(&e))
        .with_context(|| format!("loading {}", path.display()))
}

fn shape(dims: &[usize]) -> Retained<NSArray<NSNumber>> {
    let dims: Vec<Retained<NSNumber>> = dims.iter().map(|&d| NSNumber::new_usize(d)).collect();
    NSArray::from_retained_slice(&dims)
}

fn numbers(array: &NSArray<NSNumber>) -> Vec<usize> {
    array.iter().map(|n| n.as_isize().max(0) as usize).collect()
}

/// Whether `strides` are those of a packed row-major array of `shape`.
fn packed(shape: &[usize], strides: &[usize]) -> bool {
    let mut expected = 1;
    for (&dim, &stride) in shape.iter().zip(strides).rev() {
        if dim > 1 && stride != expected {
            return false;
        }
        expected *= dim;
    }
    true
}

trait Element: Copy {
    const KIND: MLMultiArrayDataType;
}

impl Element for f32 {
    const KIND: MLMultiArrayDataType = MLMultiArrayDataType::Float32;
}

impl Element for i32 {
    const KIND: MLMultiArrayDataType = MLMultiArrayDataType::Int32;
}

fn filled<T: Element>(dims: &[usize], data: &[T]) -> Result<Retained<MLMultiArray>> {
    assert_eq!(dims.iter().product::<usize>(), data.len());
    // SAFETY: a valid shape and a data type Core ML knows.
    let array = unsafe {
        MLMultiArray::initWithShape_dataType_error(MLMultiArray::alloc(), &shape(dims), T::KIND)
    }
    .map_err(|e| describe(&e))?;
    let written = Cell::new(false);
    let fill = StackBlock::new(
        |bytes: NonNull<c_void>, size: isize, strides: NonNull<NSArray<NSNumber>>| {
            // SAFETY: Core ML passes the array's strides, alive for this call.
            let strides = numbers(unsafe { strides.as_ref() });
            if !packed(dims, &strides) || (size.max(0) as usize) < size_of_val(data) {
                return;
            }
            // SAFETY: the buffer is the array's own, `size` bytes, ours to
            // write for this call; it is packed and big enough, as checked.
            unsafe {
                std::ptr::copy_nonoverlapping(data.as_ptr(), bytes.as_ptr().cast(), data.len())
            };
            written.set(true);
        },
    );
    // SAFETY: the handler runs before this returns, and borrows nothing past it.
    unsafe { array.getMutableBytesWithHandler(&fill) };
    if !written.get() {
        bail!("Core ML made a multi-array that is not packed");
    }
    Ok(array)
}

pub fn array_f32(dims: &[usize], data: &[f32]) -> Result<Retained<MLMultiArray>> {
    filled(dims, data)
}

pub fn array_i32(dims: &[usize], data: &[i32]) -> Result<Retained<MLMultiArray>> {
    filled(dims, data)
}

/// The array's elements in row-major order, and its shape.
fn read<T: Element>(array: &MLMultiArray) -> Result<(Vec<T>, Vec<usize>)> {
    // SAFETY: plain property reads.
    let (kind, dims, strides) = unsafe {
        (
            array.dataType(),
            numbers(&array.shape()),
            numbers(&array.strides()),
        )
    };
    if kind != T::KIND {
        bail!("a Core ML output is of type {:?}, not {:?}", kind, T::KIND);
    }
    let count: usize = dims.iter().product();
    let span = 1 + dims
        .iter()
        .zip(&strides)
        .map(|(&d, &s)| d.saturating_sub(1) * s)
        .sum::<usize>();
    let out = Cell::new(None);
    let copy = StackBlock::new(|bytes: NonNull<c_void>, size: isize| {
        if count == 0 || (size.max(0) as usize) < span * size_of::<T>() {
            return;
        }
        // SAFETY: the buffer is the array's own, `size` bytes, readable for
        // this call; it holds `span` elements, as checked.
        let all = unsafe { std::slice::from_raw_parts(bytes.as_ptr().cast::<T>(), span) };
        out.set(Some(if packed(&dims, &strides) {
            all[..count].to_vec()
        } else {
            gather(all, &dims, &strides)
        }));
    });
    // SAFETY: the handler runs before this returns, and borrows nothing past it.
    unsafe { array.getBytesWithHandler(&copy) };
    let data = out
        .take()
        .ok_or_else(|| anyhow!("a Core ML output could not be read"))?;
    Ok((data, dims))
}

/// Copy a strided array into row-major order.
fn gather<T: Copy>(all: &[T], dims: &[usize], strides: &[usize]) -> Vec<T> {
    let count: usize = dims.iter().product();
    let mut out = Vec::with_capacity(count);
    let mut index = vec![0; dims.len()];
    for _ in 0..count {
        out.push(all[index.iter().zip(strides).map(|(i, s)| i * s).sum::<usize>()]);
        for d in (0..dims.len()).rev() {
            index[d] += 1;
            if index[d] < dims[d] {
                break;
            }
            index[d] = 0;
        }
    }
    out
}

pub fn read_f32(array: &MLMultiArray) -> Result<(Vec<f32>, Vec<usize>)> {
    read(array)
}

pub fn read_i32(array: &MLMultiArray) -> Result<Vec<i32>> {
    read(array).map(|(data, _)| data)
}

/// Run `model` on the named inputs.
pub fn predict(model: &MLModel, inputs: &[(&NSString, &MLMultiArray)]) -> Result<Output> {
    // SAFETY: wrapping valid arrays.
    let values: Vec<Retained<MLFeatureValue>> = inputs
        .iter()
        .map(|(_, array)| unsafe { MLFeatureValue::featureValueWithMultiArray(array) })
        .collect();
    let keys: Vec<&NSString> = inputs.iter().map(|(key, _)| *key).collect();
    let objects: Vec<&AnyObject> = values.iter().map(|v| v.as_ref()).collect();
    let dictionary = NSDictionary::<NSString, AnyObject>::from_slices(&keys, &objects);
    // SAFETY: every value in the dictionary is a feature value, as required;
    // the prediction takes valid features and returns its error.
    unsafe {
        let features = MLDictionaryFeatureProvider::initWithDictionary_error(
            MLDictionaryFeatureProvider::alloc(),
            &dictionary,
        )
        .map_err(|e| describe(&e))?;
        model
            .predictionFromFeatures_error(ProtocolObject::from_ref(&*features))
            .map_err(|e| describe(&e))
    }
}

/// The multi-array a prediction gave as `name`.
pub fn output(output: &Output, name: &NSString) -> Result<Retained<MLMultiArray>> {
    // SAFETY: looking up a feature by name; a missing one is `None`.
    unsafe {
        output
            .featureValueForName(name)
            .and_then(|v| v.multiArrayValue())
    }
    .ok_or_else(|| anyhow!("Core ML gave no {name}"))
}

/// Where Core ML plans to run a model's operations.
#[derive(Clone, Copy, Debug, Default)]
pub struct Placement {
    pub neural_engine: usize,
    pub gpu: usize,
    pub cpu: usize,
    /// The estimated cost of the operations on the Neural Engine, and of all,
    /// each as Core ML weighs it.
    pub neural_engine_cost: f64,
    pub cost: f64,
}

impl Placement {
    pub fn operations(&self) -> usize {
        self.neural_engine + self.gpu + self.cpu
    }

    /// The share of operations on the Neural Engine.
    pub fn neural_engine_share(&self) -> f64 {
        self.neural_engine as f64 / self.operations().max(1) as f64
    }

    /// The share of the work on the Neural Engine, by Core ML's estimate.
    pub fn neural_engine_cost_share(&self) -> f64 {
        if self.cost > 0.0 {
            self.neural_engine_cost / self.cost
        } else {
            0.0
        }
    }
}

/// Ask Core ML which device it prefers for each operation of the model at
/// `path` on `units` (macOS 14.4 and later). Constants are not counted.
pub fn placement(path: &Path, units: MLComputeUnits) -> Result<Placement> {
    let url = url(path)?;
    let configuration = configuration(units);
    let (sender, receiver) = mpsc::channel();
    let handler = RcBlock::new(move |plan: *mut MLComputePlan, error: *mut NSError| {
        // SAFETY: Core ML passes a valid plan or a valid error, alive for this call.
        let result = match unsafe { plan.as_ref() } {
            Some(plan) => Ok(tally(plan)),
            None => Err(unsafe { error.as_ref() }
                .map(describe)
                .unwrap_or_else(|| anyhow!("Core ML made no compute plan"))),
        };
        let _ = sender.send(result);
    });
    // SAFETY: valid arguments; the handler is retained by Core ML until it runs.
    unsafe {
        MLComputePlan::loadContentsOfURL_configuration_completionHandler(
            &url,
            &configuration,
            &handler,
        )
    };
    receiver
        .recv_timeout(Duration::from_secs(600))
        .context("waiting for Core ML's compute plan")?
}

fn tally(plan: &MLComputePlan) -> Placement {
    let mut placement = Placement::default();
    // SAFETY: reading the plan Core ML just made, on the thread it gave it.
    unsafe {
        let Some(program) = plan.modelStructure().program() else {
            return placement;
        };
        if let Some(main) = program
            .functions()
            .objectForKey(&NSString::from_str("main"))
        {
            walk(plan, &main.block(), &mut placement);
        }
    }
    placement
}

/// # Safety
///
/// `block` must belong to `plan`'s model.
unsafe fn walk(
    plan: &MLComputePlan,
    block: &MLModelStructureProgramBlock,
    placement: &mut Placement,
) {
    // SAFETY: the caller's; every object here is the plan's own.
    unsafe {
        for operation in block.operations().iter() {
            if operation.operatorName().to_string() != "const"
                && let Some(usage) = plan.computeDeviceUsageForMLProgramOperation(&operation)
            {
                let device = usage.preferredComputeDevice();
                let cost = plan
                    .estimatedCostOfMLProgramOperation(&operation)
                    .map_or(0.0, |c| c.weight());
                placement.cost += cost;
                if device.isKindOfClass(MLNeuralEngineComputeDevice::class()) {
                    placement.neural_engine += 1;
                    placement.neural_engine_cost += cost;
                } else if device.isKindOfClass(MLGPUComputeDevice::class()) {
                    placement.gpu += 1;
                } else {
                    placement.cpu += 1;
                }
            }
            for inner in operation.blocks().iter() {
                walk(plan, &inner, placement);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrays_round_trip() {
        let data: Vec<f32> = (0..24).map(|i| i as f32).collect();
        let array = array_f32(&[2, 3, 4], &data).unwrap();
        let (back, dims) = read_f32(&array).unwrap();
        assert_eq!(dims, vec![2, 3, 4]);
        assert_eq!(back, data);
        let ints = array_i32(&[1, 1], &[7]).unwrap();
        assert_eq!(read_i32(&ints).unwrap(), vec![7]);
    }

    #[test]
    fn strided_arrays_are_gathered_in_order() {
        // A 2 x 3 array padded to rows of 4.
        let all = [0, 1, 2, -1, 3, 4, 5, -1];
        assert_eq!(gather(&all, &[2, 3], &[4, 1]), vec![0, 1, 2, 3, 4, 5]);
        assert!(!packed(&[2, 3], &[4, 1]));
        assert!(packed(&[1, 2, 3], &[6, 3, 1]));
    }
}
