import math,random,struct
rng=random.Random(3060)
with open("orbit.bin","wb") as out:
    for i in range(10000):
        r=math.sqrt(rng.uniform(22**2,115**2))
        a=rng.random()*math.tau
        c,s=math.cos(a),math.sin(a)
        v=math.sqrt(22000/r)*rng.uniform(.92,1.08)
        out.write(struct.pack("<6f",r*c,rng.uniform(-3,3),r*s,-v*s,rng.uniform(-.5,.5),v*c))
