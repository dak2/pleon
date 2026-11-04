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
