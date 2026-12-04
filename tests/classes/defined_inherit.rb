module DefInhMixin
  MIXED = 1
end

class DefInhBase
  BASE = 2
  LATE = 3
  p defined?(LATE)
end

class DefInhChild < DefInhBase
  include DefInhMixin

  def probe
    [defined?(BASE), defined?(MIXED), defined?(LATE), defined?(DefInhChild::BASE), defined?(DefInhChild::MIXED)]
  end

  def missing
    [defined?(NOPE), defined?(DefInhChild::NOPE), defined?(DefInhRbsOnly), defined?(DefInhBase::Unset)]
  end
end

module DefInhOuter
  OUT = 4

  class Inner
    def look
      [defined?(OUT), defined?(Inner), defined?(DefInhOuter::OUT), defined?(::OUT), defined?(Inner::OUT)]
    end
  end
end

p DefInhChild.new.probe
p DefInhChild.new.missing
p DefInhOuter::Inner.new.look
p defined?(DefInhChild::BASE)
p defined?(DefInhChild::MIXED)
p defined?(DefInhChild::LATE)
p defined?(DefInhChild::Nope)
p defined?(DefInhOuter::Inner)
p defined?(DefInhOuter::OUT)
p defined?(DefInhOuter::Inner::OUT)
p defined?(DefInhRbsOnly)
p defined?(DefInhRbsOnly::LIM)
p defined?(DefInhBase::Unset)
