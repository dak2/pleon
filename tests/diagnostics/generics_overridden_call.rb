class GodBase
  def m(x)
    x
  end
end

class GodSub < GodBase
  def m(x)
    x
  end
end

class GodCat
  def m(x)
    x
  end
end

class GodDog
  def m(x)
    x
  end
end

GodBase.new.m(1)
pet = true ? GodCat.new : GodDog.new
pet.m(1)

class GodImpl
  def g(x)
    x
  end
end

def use_god(o)
  o.g(1)
end

use_god(GodImpl.new)
