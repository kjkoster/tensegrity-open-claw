// The tube's level-to-duty table: for each level, 0 bars at rest to 255 bars closed, the duty of
// the tube pin's carrier, in ten-thousandths of its period (drive.h's PWM_RANGE).
//
// PLACEHOLDER, NOT MEASURED. A straight line from 0 to half the period. The transistor stage, the
// rectifier and the tube each curve, so the bars will not close evenly with the level until this
// is replaced by a measured table: the duty at which the bars stand where each level should put
// them. Replace the 256 values and nothing else; drive.h refuses to build a table that goes above
// half the period or ever falls.

#pragma once

#include <stdint.h>

namespace cateyes {

constexpr bool TUBE_DUTY_MEASURED = false;

constexpr uint16_t TUBE_DUTY[256] = {
       0,   20,   39,   59,   78,   98,  118,  137,  157,  176,  196,  216,  235,  255,  275,  294,
     314,  333,  353,  373,  392,  412,  431,  451,  471,  490,  510,  529,  549,  569,  588,  608,
     627,  647,  667,  686,  706,  725,  745,  765,  784,  804,  824,  843,  863,  882,  902,  922,
     941,  961,  980, 1000, 1020, 1039, 1059, 1078, 1098, 1118, 1137, 1157, 1176, 1196, 1216, 1235,
    1255, 1275, 1294, 1314, 1333, 1353, 1373, 1392, 1412, 1431, 1451, 1471, 1490, 1510, 1529, 1549,
    1569, 1588, 1608, 1627, 1647, 1667, 1686, 1706, 1725, 1745, 1765, 1784, 1804, 1824, 1843, 1863,
    1882, 1902, 1922, 1941, 1961, 1980, 2000, 2020, 2039, 2059, 2078, 2098, 2118, 2137, 2157, 2176,
    2196, 2216, 2235, 2255, 2275, 2294, 2314, 2333, 2353, 2373, 2392, 2412, 2431, 2451, 2471, 2490,
    2510, 2529, 2549, 2569, 2588, 2608, 2627, 2647, 2667, 2686, 2706, 2725, 2745, 2765, 2784, 2804,
    2824, 2843, 2863, 2882, 2902, 2922, 2941, 2961, 2980, 3000, 3020, 3039, 3059, 3078, 3098, 3118,
    3137, 3157, 3176, 3196, 3216, 3235, 3255, 3275, 3294, 3314, 3333, 3353, 3373, 3392, 3412, 3431,
    3451, 3471, 3490, 3510, 3529, 3549, 3569, 3588, 3608, 3627, 3647, 3667, 3686, 3706, 3725, 3745,
    3765, 3784, 3804, 3824, 3843, 3863, 3882, 3902, 3922, 3941, 3961, 3980, 4000, 4020, 4039, 4059,
    4078, 4098, 4118, 4137, 4157, 4176, 4196, 4216, 4235, 4255, 4275, 4294, 4314, 4333, 4353, 4373,
    4392, 4412, 4431, 4451, 4471, 4490, 4510, 4529, 4549, 4569, 4588, 4608, 4627, 4647, 4667, 4686,
    4706, 4725, 4745, 4765, 4784, 4804, 4824, 4843, 4863, 4882, 4902, 4922, 4941, 4961, 4980, 5000,
};

}  // namespace cateyes
