class Exception
  def initialize(message = nil)
    @message = message
  end

  def to_s
    m = @message
    if m
      m
    else
      self.class.name
    end
  end

  def message
    to_s
  end

  # Not called from Ruby: the runtime reports an uncaught exception with
  # the message a subclass may override.
  def __pleon_report_message
    message
  end
end

class NoMemoryError < Exception
end

class ScriptError < Exception
end

class LoadError < ScriptError
end

class NotImplementedError < ScriptError
end

class SyntaxError < ScriptError
end

class SecurityError < Exception
end

class SignalException < Exception
end

class Interrupt < SignalException
end

class SystemExit < Exception
  def initialize(message = "exit")
    @status = 0
    super(message)
  end

  def status
    @status
  end

  def success?
    @status == 0
  end
end

class SystemStackError < Exception
end

class StandardError < Exception
end

class ArgumentError < StandardError
end

class UncaughtThrowError < ArgumentError
end

class EncodingError < StandardError
end

class FiberError < StandardError
end

class IOError < StandardError
end

class EOFError < IOError
end

class IndexError < StandardError
end

class KeyError < IndexError
end

class StopIteration < IndexError
end

class ClosedQueueError < StopIteration
end

class LocalJumpError < StandardError
end

class NameError < StandardError
end

class NoMethodError < NameError
end

class RangeError < StandardError
end

class FloatDomainError < RangeError
end

class RegexpError < StandardError
end

class RuntimeError < StandardError
end

class FrozenError < RuntimeError
end

class ThreadError < StandardError
end

class TypeError < StandardError
end

class ZeroDivisionError < StandardError
end

class NoMatchingPatternError < StandardError
end

class NoMatchingPatternKeyError < NoMatchingPatternError
end
