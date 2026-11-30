#target AfterEffects

/**************************************
Scene : Scene
Resolution : 1920 x 1080
Duration : 0.500000
FPS : 24.000000
Date : 2026-11-29 21:23:39.694363
Exported with io_export_after_effects.py
**************************************/



function compFromBlender(){

var compName = prompt("Blender Comp's Name \nEnter Name of newly created Composition","_test","Composition's Name");
if (compName){
var newComp = app.project.items.addComp(compName, 1920, 1080, 1.000000, 0.500000, 24.000000);
newComp.displayStartTime = 0.083333;


// **************  CAMERA 3D MARKERS  **************


// **************  OBJECTS  **************

var _Target = newComp.layers.addNull();
_Target.threeDLayer = true;
_Target.source.name = "_Target";
_Target.property("position").setValuesAtTimes([0.000000,0.041667,0.083333,0.125000,0.166667,0.208333,0.250000,0.291667,0.333333,0.375000,0.416667,0.458333,],[[960.000000,440.000000,0.000000],[964.658151,440.000000,2.329076],[977.430501,440.000000,8.715250],[996.513892,440.000000,18.256946],[1020.105175,440.000000,30.052587],[1046.401194,440.000000,43.200597],[1073.598800,440.000000,56.799400],[1099.894807,440.000000,69.947404],[1123.486111,440.000000,81.743056],[1142.569504,440.000000,91.284752],[1155.341873,440.000000,97.670937],[1160.000000,440.000000,100.000000],]);
_Target.property("orientation").setValue([-90.000000,-0.000000,0.000000],);
_Target.property("scale").setValue([100.000000,100.000000,100.000000],);

var _Floor_mark = newComp.layers.addNull();
_Floor_mark.threeDLayer = true;
_Floor_mark.source.name = "_Floor_mark";
_Floor_mark.property("position").setValue([860.000000,540.000000,200.000000],);
_Floor_mark.property("orientation").setValue([-90.000000,-0.000000,0.000000],);
_Floor_mark.property("scale").setValue([100.000000,100.000000,100.000000],);


// **************  SOLIDS  **************


// **************  IMAGES  **************


// **************  LIGHTS  **************

var POINT_Point = newComp.layers.addLight("POINT_Point", [0.0, 0.0]);
POINT_Point.autoOrient = AutoOrientType.NO_AUTO_ORIENT;
POINT_Point.property("position").setValue([1160.000000,240.000000,-200.000000],);
POINT_Point.property("orientation").setValue([-60.852571,-7.435473,-13.064313],);
POINT_Point.property("intensity").setValue([100000.000000],);
POINT_Point.property("Color").setValue([1.000000,0.800000,0.600000],);

var SUN_Sun = newComp.layers.addLight("SUN_Sun", [0.0, 0.0]);
SUN_Sun.autoOrient = AutoOrientType.NO_AUTO_ORIENT;
SUN_Sun.property("position").setValue([960.000000,-60.000000,0.000000],);
SUN_Sun.property("orientation").setValue([-60.852571,-7.435473,-13.064313],);
SUN_Sun.property("intensity").setValue([300.000000],);
SUN_Sun.property("Color").setValue([1.000000,0.800000,0.600000],);

var SPOT_Spot = newComp.layers.addLight("SPOT_Spot", [0.0, 0.0]);
SPOT_Spot.autoOrient = AutoOrientType.NO_AUTO_ORIENT;
SPOT_Spot.property("position").setValue([660.000000,140.000000,-300.000000],);
SPOT_Spot.property("orientation").setValue([-60.852571,-7.435473,-13.064313],);
SPOT_Spot.property("intensity").setValue([100000.000000],);
SPOT_Spot.property("Color").setValue([1.000000,0.800000,0.600000],);
SPOT_Spot.property("Cone Angle").setValue([39.999999],);
SPOT_Spot.property("Cone Feather").setValue([25.000000],);

var AREA_Area = newComp.layers.addLight("AREA_Area", [0.0, 0.0]);
AREA_Area.autoOrient = AutoOrientType.NO_AUTO_ORIENT;
AREA_Area.property("position").setValue([960.000000,40.000000,-400.000000],);
AREA_Area.property("orientation").setValue([-60.852571,-7.435473,-13.064313],);
AREA_Area.property("intensity").setValue([100000.000000],);
AREA_Area.property("Color").setValue([1.000000,0.800000,0.600000],);
AREA_Area.property("Size").setValue([200.000000,100.000000],);


// **************  CAMERAS  **************

var _Camera = newComp.layers.addCamera("_Camera",[0,0]);
_Camera.autoOrient = AutoOrientType.NO_AUTO_ORIENT;
_Camera.property("position").setValuesAtTimes([0.000000,0.041667,0.083333,0.125000,0.166667,0.208333,0.250000,0.291667,0.333333,0.375000,0.416667,0.458333,],[[960.000000,340.000000,-800.000000],[966.987227,337.670913,-795.341825],[986.145750,331.284752,-782.569504],[1014.770839,321.743050,-763.486099],[1050.157759,309.947410,-739.894819],[1089.601789,296.799412,-713.598824],[1130.398200,283.200612,-686.401224],[1169.842229,270.052590,-660.105181],[1205.229197,258.256950,-636.513901],[1233.854256,248.715248,-617.430496],[1253.012810,242.329063,-604.658127],[1260.000000,240.000000,-600.000000],]);
_Camera.property("orientation").setValuesAtTimes([0.000000,0.041667,0.083333,0.125000,0.166667,0.208333,0.250000,0.291667,0.333333,0.375000,0.416667,0.458333,],[[-10.000002,-0.000000,0.000000],[-10.233431,-0.573007,-0.103444],[-10.879205,-2.139690,-0.411131],[-11.862253,-4.467164,-0.937272],[-13.114002,-7.319360,-1.700021],[-14.567391,-10.460738,-2.701381],[-16.148730,-13.660965,-3.912161],[-17.767485,-16.700277,-5.261131],[-19.307146,-19.374318,-6.629149],[-20.621022,-21.496316,-7.850992],[-21.537906,-22.894007,-8.728993],[-21.880235,-23.398963,-9.061593],]);
_Camera.property("zoom").setValuesAtTimes([0.000000,0.041667,0.083333,0.125000,0.166667,0.208333,0.250000,0.291667,0.333333,0.375000,0.416667,0.458333,],[1866.666667,1910.142619,2029.351400,2207.463175,2427.648315,2673.077799,2926.922201,3172.351685,3392.537028,3570.648600,3689.857585,3733.333333,]);
_Camera.property("Depth of Field").setValue(1,);
_Camera.property("Focus Distance").setValue(600.000000,);
_Camera.property("Aperture").setValuesAtTimes([0.000000,0.041667,0.083333,0.125000,0.166667,0.208333,0.250000,0.291667,0.333333,0.375000,0.416667,0.458333,],[66.666668,68.219380,72.476837,78.837972,86.701727,95.467066,104.532938,113.298276,121.162039,127.523166,131.780630,133.333336,]);
_Camera.property("Blur Level").setValuesAtTimes([0.000000,0.041667,0.083333,0.125000,0.166667,0.208333,0.250000,0.291667,0.333333,0.375000,0.416667,0.458333,],[17.716535,17.693821,17.631838,17.540032,17.427853,17.304492,17.178725,17.058854,16.952726,16.867840,16.811499,16.791045,]);



}else{alert ("Exit Import Blender animation data \nNo Comp name has been chosen","EXIT")};}


app.beginUndoGroup("Import Blender animation data");
compFromBlender();
app.endUndoGroup();


