//! The little of Core ML say's Kokoro and Pocket and listen's Parakeet
//! need: load a compiled model, read what it takes and gives, make and
//! read multi-arrays, run a prediction, and ask where a model would run.
//! Every call into Core ML is here.

use anyhow::{Context, Result, anyhow, bail};
use block2::{RcBlock, StackBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, ClassType};
use objc2_core_ml::{
    MLComputePlan, MLComputeUnits, MLDictionaryFeatureProvider, MLFeatureDescription,
    MLFeatureProvider, MLFeatureValue, MLGPUComputeDevice, MLModel, MLModelConfiguration,
    MLModelStructureProgramBlock, MLMultiArray, MLMultiArrayDataType, MLNeuralEngineComputeDevice,
    MLPredictionOptions,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSError, NSNumber, NSObjectProtocol, NSString, NSURL,
};
use std::alloc::Layout;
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

/// A multi-array a model takes or gives, as its description declares it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feature {
    pub name: String,
    pub shape: Vec<usize>,
    pub kind: MLMultiArrayDataType,
}

/// The multi-arrays `model` takes, and those it gives, each by name.
pub fn features(model: &MLModel) -> (Vec<Feature>, Vec<Feature>) {
    // SAFETY: reading the model's own description.
    unsafe {
        let description = model.modelDescription();
        (
            listed(&description.inputDescriptionsByName()),
            listed(&description.outputDescriptionsByName()),
        )
    }
}

fn listed(features: &NSDictionary<NSString, MLFeatureDescription>) -> Vec<Feature> {
    let (names, descriptions) = features.to_vecs();
    let mut listed: Vec<Feature> = names
        .iter()
        .zip(&descriptions)
        .filter_map(|(name, description)| {
            // SAFETY: plain property reads of a description Core ML made.
            let (shape, kind) = unsafe {
                let constraint = description.multiArrayConstraint()?;
                (constraint.shape(), constraint.dataType())
            };
            Some(Feature {
                name: name.to_string(),
                shape: numbers(&shape),
                kind,
            })
        })
        .collect();
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    listed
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

/// An IEEE half-precision float, as the Neural Engine's models take and
/// give them: the bits, converted to and from f32 by hand, since Rust has
/// no stable f16 yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Half(pub u16);

impl Half {
    pub fn to_f32(self) -> f32 {
        let h = u32::from(self.0);
        let sign = (h & 0x8000) << 16;
        let exponent = (h >> 10) & 0x1f;
        let mantissa = h & 0x3ff;
        let bits = match exponent {
            0 if mantissa == 0 => sign,
            // Subnormal: renormalise around the leading one.
            0 => {
                let shift = mantissa.leading_zeros() - 21;
                let mantissa = (mantissa << shift) & 0x3ff;
                sign | ((113 - shift) << 23) | (mantissa << 13)
            }
            0x1f => sign | 0x7f80_0000 | (mantissa << 13),
            _ => sign | ((exponent + 112) << 23) | (mantissa << 13),
        };
        f32::from_bits(bits)
    }
}

impl From<f32> for Half {
    /// To the nearest half, ties to even; beyond its range, infinity.
    fn from(x: f32) -> Self {
        let bits = x.to_bits();
        let sign = ((bits >> 16) & 0x8000) as u16;
        let exponent = ((bits >> 23) & 0xff) as i32;
        let mantissa = bits & 0x7f_ffff;
        if exponent == 0xff {
            let nan = if mantissa != 0 { 0x200 } else { 0 };
            return Half(sign | 0x7c00 | nan);
        }
        let e = exponent - 112;
        if e >= 0x1f {
            return Half(sign | 0x7c00);
        }
        if e < -10 {
            return Half(sign);
        }
        // Normal halves keep 10 of the 23 mantissa bits; subnormal ones
        // fewer, the implicit one made explicit and shifted down with them.
        // A carry out of the mantissa rounds up into the exponent, as it
        // should, infinity included.
        let (half, rest, midpoint) = if e > 0 {
            (
                ((e as u32) << 10) | (mantissa >> 13),
                mantissa & 0x1fff,
                0x1000,
            )
        } else {
            let shift = (14 - e) as u32;
            let value = mantissa | 0x80_0000;
            (value >> shift, value & ((1 << shift) - 1), 1 << (shift - 1))
        };
        let rounded = if rest > midpoint || (rest == midpoint && half & 1 == 1) {
            half + 1
        } else {
            half
        };
        Half(sign | rounded as u16)
    }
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

impl Element for Half {
    const KIND: MLMultiArrayDataType = MLMultiArrayDataType::Float16;
}

/// Zeroed bytes kept past the end of every array's buffer. The BNNS kernels
/// Core ML runs on the CPU read a little past an input's end, and a buffer
/// that ends exactly at a page boundary then faults: FluidAudio met it in
/// Kokoro's vocoder on macOS 27 and keeps this much slack, a whole page,
/// behind every input.
const SLACK: usize = 16_384;

/// A packed array of `dims` holding `data`, in a buffer of this crate's
/// own with `SLACK` behind it, freed when Core ML lets go of the array.
fn filled<T: Element>(dims: &[usize], data: &[T]) -> Result<Retained<MLMultiArray>> {
    assert_eq!(dims.iter().product::<usize>(), data.len());
    let layout = Layout::from_size_align(size_of_val(data) + SLACK, 64).expect("a modest size");
    // SAFETY: the layout has a size, SLACK at least.
    let buffer = unsafe { std::alloc::alloc_zeroed(layout) };
    let Some(buffer) = NonNull::new(buffer) else {
        std::alloc::handle_alloc_error(layout);
    };
    // SAFETY: the buffer is fresh, ours, and `data`'s size at least.
    unsafe {
        std::ptr::copy_nonoverlapping(
            data.as_ptr().cast::<u8>(),
            buffer.as_ptr(),
            size_of_val(data),
        )
    };
    let free = RcBlock::new(move |bytes: NonNull<c_void>| {
        // SAFETY: Core ML gives back the buffer it was given, allocated
        // with this layout, once nothing of its reads it any more.
        unsafe { std::alloc::dealloc(bytes.as_ptr().cast(), layout) };
    });
    // SAFETY: a valid buffer of the shape's size, packed strides and a
    // data type Core ML knows; the block frees the buffer and nothing else.
    unsafe {
        MLMultiArray::initWithDataPointer_shape_dataType_strides_deallocator_error(
            MLMultiArray::alloc(),
            buffer.cast(),
            &shape(dims),
            T::KIND,
            &shape(&packed_strides(dims)),
            Some(&free),
        )
    }
    .map_err(|e| describe(&e))
}

/// The strides of a packed row-major array of `dims`.
fn packed_strides(dims: &[usize]) -> Vec<usize> {
    let mut strides = vec![1; dims.len()];
    for i in (0..dims.len().saturating_sub(1)).rev() {
        strides[i] = strides[i + 1] * dims[i + 1];
    }
    strides
}

pub fn array_f32(dims: &[usize], data: &[f32]) -> Result<Retained<MLMultiArray>> {
    filled(dims, data)
}

pub fn array_i32(dims: &[usize], data: &[i32]) -> Result<Retained<MLMultiArray>> {
    filled(dims, data)
}

/// A half-precision array holding `data`, rounded to halves.
pub fn array_half(dims: &[usize], data: &[f32]) -> Result<Retained<MLMultiArray>> {
    let halves: Vec<Half> = data.iter().map(|&x| Half::from(x)).collect();
    filled(dims, &halves)
}

/// A packed half-precision copy of a single- or half-precision array: an
/// output made into the next model's input.
pub fn rehalf(array: &MLMultiArray) -> Result<Retained<MLMultiArray>> {
    let (data, dims) = read_half(array)?;
    filled(&dims, &data)
}

/// A packed single-precision copy of a single- or half-precision array.
pub fn refloat(array: &MLMultiArray) -> Result<Retained<MLMultiArray>> {
    let (data, dims) = read_f32(array)?;
    filled(&dims, &data)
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

/// A single- or half-precision array's elements as f32, and its shape.
pub fn read_f32(array: &MLMultiArray) -> Result<(Vec<f32>, Vec<usize>)> {
    // SAFETY: a plain property read.
    if unsafe { array.dataType() } == MLMultiArrayDataType::Float16 {
        let (halves, dims) = read::<Half>(array)?;
        return Ok((halves.into_iter().map(Half::to_f32).collect(), dims));
    }
    read(array)
}

/// A single- or half-precision array's elements as halves, and its shape.
pub fn read_half(array: &MLMultiArray) -> Result<(Vec<Half>, Vec<usize>)> {
    // SAFETY: a plain property read.
    if unsafe { array.dataType() } == MLMultiArrayDataType::Float32 {
        let (floats, dims) = read::<f32>(array)?;
        return Ok((floats.into_iter().map(Half::from).collect(), dims));
    }
    read(array)
}

pub fn read_i32(array: &MLMultiArray) -> Result<Vec<i32>> {
    read(array).map(|(data, _)| data)
}

/// Run `model` on the named inputs.
pub fn predict(model: &MLModel, inputs: &[(&NSString, &MLMultiArray)]) -> Result<Output> {
    predict_into(model, inputs, &[])
}

/// As `predict`, each output named in `into` written into its array there,
/// as Core ML's output backings: an output that is the next prediction's
/// input stays in a buffer of this crate's, `SLACK` behind it, uncopied.
pub fn predict_into(
    model: &MLModel,
    inputs: &[(&NSString, &MLMultiArray)],
    into: &[(&NSString, &MLMultiArray)],
) -> Result<Output> {
    // SAFETY: wrapping valid arrays.
    let values: Vec<Retained<MLFeatureValue>> = inputs
        .iter()
        .map(|(_, array)| unsafe { MLFeatureValue::featureValueWithMultiArray(array) })
        .collect();
    let keys: Vec<&NSString> = inputs.iter().map(|(key, _)| *key).collect();
    let objects: Vec<&AnyObject> = values.iter().map(|v| v.as_ref()).collect();
    let dictionary = NSDictionary::<NSString, AnyObject>::from_slices(&keys, &objects);
    let backing_keys: Vec<&NSString> = into.iter().map(|(key, _)| *key).collect();
    let backings: Vec<&AnyObject> = into.iter().map(|(_, array)| array.as_ref()).collect();
    let backings = NSDictionary::<NSString, AnyObject>::from_slices(&backing_keys, &backings);
    // SAFETY: every value in the dictionary is a feature value, as required,
    // and every backing a multi-array; the prediction takes valid features
    // and returns its error.
    unsafe {
        let features = MLDictionaryFeatureProvider::initWithDictionary_error(
            MLDictionaryFeatureProvider::alloc(),
            &dictionary,
        )
        .map_err(|e| describe(&e))?;
        let features = ProtocolObject::from_ref(&*features);
        if into.is_empty() {
            return model
                .predictionFromFeatures_error(features)
                .map_err(|e| describe(&e));
        }
        let options = MLPredictionOptions::new();
        options.setOutputBackings(&backings);
        model
            .predictionFromFeatures_options_error(features, &options)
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
    fn halves_round_trip() {
        for x in [
            0.0f32,
            -0.0,
            1.0,
            -2.5,
            65504.0,
            1024.0,
            -(1365.0 / 4096.0),
            2f32.powi(-15),
            2f32.powi(-24),
        ] {
            assert_eq!(Half::from(x).to_f32(), x, "{x}");
        }
        assert!((Half::from(0.1f32).to_f32() - 0.1).abs() < 1e-4);
        assert!(Half::from(f32::NAN).to_f32().is_nan());
        assert_eq!(Half::from(f32::INFINITY).to_f32(), f32::INFINITY);
        assert_eq!(Half::from(f32::NEG_INFINITY).to_f32(), f32::NEG_INFINITY);
        assert_eq!(Half::from(1e6f32).to_f32(), f32::INFINITY, "overflow");
        assert_eq!(Half::from(1e-9f32).to_f32(), 0.0, "underflow");
        // To nearest, ties to even: 1 + 2^-11 is halfway to the next half.
        let ulp = 2f32.powi(-10);
        assert_eq!(Half::from(1.0 + ulp / 2.0).to_f32(), 1.0);
        assert_eq!(Half::from(1.0 + 1.5 * ulp).to_f32(), 1.0 + 2.0 * ulp);
        assert_eq!(Half::from(1.0 + 0.6 * ulp).to_f32(), 1.0 + ulp);
    }

    #[test]
    fn half_arrays_round_trip_and_copy_in_either_precision() {
        let data: Vec<f32> = (0..6).map(|i| i as f32 * 0.5 - 1.0).collect();
        let half = array_half(&[2, 3], &data).unwrap();
        assert_eq!(read_f32(&half).unwrap(), (data.clone(), vec![2, 3]));
        let single = array_f32(&[2, 3], &data).unwrap();
        for (from, to, kind) in [
            (&half, rehalf(&half).unwrap(), MLMultiArrayDataType::Float16),
            (
                &single,
                rehalf(&single).unwrap(),
                MLMultiArrayDataType::Float16,
            ),
            (
                &half,
                refloat(&half).unwrap(),
                MLMultiArrayDataType::Float32,
            ),
            (
                &single,
                refloat(&single).unwrap(),
                MLMultiArrayDataType::Float32,
            ),
        ] {
            // SAFETY: a plain property read.
            assert_eq!(unsafe { to.dataType() }, kind);
            assert_eq!(read_f32(&to).unwrap(), (data.clone(), vec![2, 3]));
            assert_ne!(
                Retained::as_ptr(from),
                Retained::as_ptr(&to),
                "a copy, not the array itself"
            );
        }
        assert!(read_i32(&half).is_err(), "not an integer array");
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
